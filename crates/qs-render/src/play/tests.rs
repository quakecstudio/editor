// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test; the WAD's offsets are small"
)]

use qc_progs::ModelFormats;

use crate::look::{Canvases, FovAdapt, Look};
use qs_client::{
    Anchor, BarLayout, ConsoleHold, CrosshairSettings, DevStats, Dialect, DynamicLight, EntAlpha,
    EntScale, EntitySlot, Fraction, Hud, HudItem, LmpX, ModelIndex, ParticleTexture, Placed,
    Refdef, Row, Sbar, Scene, SceneEntity, SceneParticle, ScreenPic, Stereo, StereoEye, ViewSize,
    Weapon,
};
use qs_units::Vec3;
use qs_wad::{WAD_MAGIC, WAD_TYP_QPIC};

mod told;

use super::{CONBACK, FogState, Model, Pics, Play, PlayError, fog_parse_worldspawn};
use crate::alias::tests::{MdlSpec, SkinSpec, mdl};
use crate::camera::Camera;
use crate::gpu::{EntityPass, FlatBlend, FlatDraw, Fog, ModelDepth, Rows, ViewRect, ViewSetup};
use crate::md5::tests::{Md5Spec, md5mesh};
use crate::mesh::tests::{MapSpec, bsp, palette, samples};
use crate::mesh::{Image, MapMesh, MeshBuilder, Placement};
use crate::particles::ParticleVertex;
use crate::picture::tests::solid;
use crate::sprite::tests::{SprSpec, spr};

/// A WAD2 of picture lumps: each a name, a size and one palette index for every pixel.
fn wad(lumps: &[(&str, [i32; 2], u8)]) -> Vec<u8> {
    let mut out = WAD_MAGIC.to_vec();
    out.extend(i32::try_from(lumps.len()).unwrap().to_le_bytes());
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for (name, [width, height], pixel) in lumps {
        let filepos = 12 + data.len();
        if *name == "conchars" {
            data.extend(core::iter::repeat_n(*pixel, 128 * 128));
        } else {
            data.extend(width.to_le_bytes());
            data.extend(height.to_le_bytes());
            data.extend(core::iter::repeat_n(
                *pixel,
                usize::try_from(width * height).unwrap(),
            ));
        }
        let size = 12 + data.len() - filepos;
        let mut entry = Vec::new();
        for v in [filepos, size, size] {
            entry.extend(i32::try_from(v).unwrap().to_le_bytes());
        }
        entry.extend([WAD_TYP_QPIC, 0, 0, 0]);
        let mut lump_name = [0_u8; 16];
        lump_name[..name.len()].copy_from_slice(name.as_bytes());
        entry.extend(lump_name);
        entries.push(entry);
    }
    out.extend(i32::try_from(12 + data.len()).unwrap().to_le_bytes());
    out.extend(data);
    for entry in entries {
        out.extend(entry);
    }
    out
}

// A picture of no texels is one transparent texel, the smallest texture
#[test]
fn an_empty_picture_is_one_transparent_texel() {
    let mut pics = Pics::new();
    pics.add_wad(&wad(&[("empty", [0, 0], 3)]), &palette())
        .unwrap();
    let (_, image) = pics.get("empty").unwrap();
    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(image.rgba, [0; 4]);
}

fn pics() -> Pics {
    let mut pics = Pics::new();
    pics.add_wad(
        &wad(&[
            ("sbar", [320, 24], 3),
            ("num_0", [24, 24], 255),
            ("conchars", [0, 0], 1),
            ("other", [2, 2], 5),
        ]),
        &palette(),
    )
    .unwrap();
    let mut lmp = 100_i32.to_le_bytes().to_vec();
    lmp.extend(20_i32.to_le_bytes());
    lmp.extend(core::iter::repeat_n(2_u8, 2000));
    pics.add_lmp("gfx/ranking.lmp", &lmp, &palette()).unwrap();
    pics.add_lmp("gfx/conback.lmp", &lmp, &palette()).unwrap();
    pics
}

/// A play in GLQuake's look, which the HUD and console statements describe; QuakeSpasm's
/// canvases are tested on their own (REND-13.7).
fn play() -> Play {
    let mut play = Play::new(palette(), pics(), b"");
    play.look = Look::GlQuake;
    play
}

fn hud(anchor: Anchor, items: Vec<HudItem>) -> Hud {
    Hud {
        bar: items
            .into_iter()
            .map(|item| Placed { anchor, item })
            .collect(),
        ..Hud::default()
    }
}

/// A quad's top-left corner and its size.
type Quad = ([f32; 2], [f32; 2]);

/// `play`'s 2D layer for `hud` over a frame with no blend: each draw with its quads.
fn layer(play: &mut Play, hud: &Hud) -> Vec<(FlatDraw, Vec<Quad>)> {
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(&Scene::default(), hud, &bsp, &mut mesh, 1.0);
    let flat = callback.flat;
    flat.draws
        .iter()
        .map(|draw| {
            let first = usize::try_from(draw.first).unwrap();
            let count = usize::try_from(draw.count).unwrap();
            let quads = flat.vertices[first..first + count]
                .chunks(6)
                .map(|quad| {
                    let [x, y] = quad[0].position;
                    let [x2, y2] = quad[2].position;
                    ([x, y], [x2 - x, y2 - y])
                })
                .collect();
            (*draw, quads)
        })
        .collect()
}

#[test]
fn pictures_come_from_the_wad_and_the_lmp_files() {
    let pics = pics();
    let (index, sbar) = pics.get("sbar").unwrap();
    assert_eq!(index, 0);
    assert_eq!((sbar.width, sbar.height), (320, 24));
    assert_eq!(&sbar.rgba[..4], [3, 6, 9, 255]);
    // Index 255 is transparent; `conchars` keeps index 1 and makes 0 transparent.
    assert_eq!(&pics.get("num_0").unwrap().1.rgba[..4], [0, 0, 0, 0]);
    let (_, chars) = pics.get("conchars").unwrap();
    assert_eq!((chars.width, chars.height), (128, 128));
    assert_eq!(&chars.rgba[..4], [1, 2, 3, 255]);
    let (_, ranking) = pics.get("gfx/ranking.lmp").unwrap();
    assert_eq!((ranking.width, ranking.height), (100, 20));
    assert_eq!(pics.get("missing"), None);
    let (_, graph) = pics.get("netgraph").unwrap();
    assert_eq!((graph.width, graph.height), (256, 32));
    assert!(graph.rgba.chunks(4).all(|texel| texel[3] == 0));
    // The wad's pictures, the lmp files, QuakeWorld's and Hexen II's crosshair images and the
    // net graph's texture.
    assert_eq!(pics.images().len(), 9);
    // A replaced picture keeps its index.
    let mut pics = pics;
    pics.add(
        "sbar",
        Image {
            width: 1,
            height: 1,
            rgba: vec![9; 4],
        },
    );
    assert_eq!(pics.get("sbar").unwrap().0, 0);
    // The wad's pictures, the lmp files, QuakeWorld's and Hexen II's crosshair images and the
    // net graph's texture.
    assert_eq!(pics.images().len(), 9);
    let mut bad = Pics::new();
    assert!(matches!(
        bad.add_wad(b"WAD3", &palette()),
        Err(PlayError::Wad(_))
    ));
    assert!(matches!(
        bad.add_lmp("x.lmp", b"", &palette()),
        Err(PlayError::Wad(ref m)) if m.starts_with("x.lmp: ")
    ));
}

// spec WAD-4.2: the console characters' index 0 is transparent
#[test]
fn conchars_index_0_is_transparent() {
    let mut pics = Pics::new();
    pics.add_wad(&wad(&[("conchars", [0, 0], 0)]), &palette())
        .unwrap();
    let (_, chars) = pics.get("conchars").unwrap();
    assert!(chars.rgba.iter().all(|&b| b == 0));
}

// spec HUD-1.1: the bar's pictures are drawn at `x + (vid.width - 320) / 2` and
// `y + vid.height - SBAR_HEIGHT`, from the screen's left in deathmatch; a deathmatch overlay
// is centred too (HUD-2.2)
#[test]
fn bar_items_are_centred_at_the_bottom() {
    let mut play = play();
    let sbar = HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    };
    let num = HudItem::Pic {
        name: "num_0".to_owned(),
        x: 24,
        y: -24,
    };
    let bar = layer(&mut play, &hud(Anchor::Bar, vec![sbar.clone(), num]));
    assert_eq!(bar.len(), 2, "two pictures, two draws");
    assert_eq!(bar[0].1, [([160.0, 456.0], [320.0, 24.0])]);
    assert_eq!(bar[0].0.pic, Some(0));
    assert_eq!(bar[0].0.blend, FlatBlend::AlphaTest);
    assert_eq!(bar[1].1, [([184.0, 432.0], [24.0, 24.0])]);
    let deathmatch = Hud {
        bar_layout: BarLayout::Across,
        ..hud(Anchor::Bar, vec![sbar.clone()])
    };
    assert_eq!(
        layer(&mut play, &deathmatch)[0].1,
        [([0.0, 456.0], [320.0, 24.0])]
    );
    assert_eq!(
        layer(&mut play, &hud(Anchor::Centered, vec![sbar.clone()]))[0].1,
        [([160.0, 0.0], [320.0, 24.0])]
    );
    assert_eq!(
        layer(&mut play, &hud(Anchor::Screen, vec![sbar.clone()]))[0].1,
        [([0.0, 0.0], [320.0, 24.0])]
    );
    // A picture that is not loaded draws nothing.
    let missing = HudItem::Pic {
        name: "nope".to_owned(),
        x: 0,
        y: 0,
    };
    assert!(layer(&mut play, &hud(Anchor::Bar, vec![missing])).is_empty());
    // Two pictures of one texture join one draw.
    let twice = layer(&mut play, &hud(Anchor::Bar, vec![sbar.clone(), sbar]));
    assert_eq!(twice.len(), 1);
    assert_eq!(twice[0].0.count, 12);
}

// spec HUD-2.3: a `.lmp` with no x is centred, `(vid.width - pic->width) / 2`
#[test]
fn lmp_pictures_centre_when_asked() {
    let mut play = play();
    let centred = HudItem::Lmp {
        path: "gfx/ranking.lmp".to_owned(),
        x: LmpX::Centred,
        y: 8,
    };
    let placed = HudItem::Lmp {
        path: "gfx/ranking.lmp".to_owned(),
        x: LmpX::At(64),
        y: 24,
    };
    let out = layer(&mut play, &hud(Anchor::Screen, vec![centred, placed]));
    assert_eq!(
        out[0].1,
        [([270.0, 8.0], [100.0, 20.0]), ([64.0, 24.0], [100.0, 20.0])]
    );
}

// spec FTEBI-29.3: the picture of a name, in any of the usual formats
#[test]
fn a_picture_that_a_program_shows() {
    let mut lmp = 3_i32.to_le_bytes().to_vec();
    lmp.extend(2_i32.to_le_bytes());
    lmp.extend([2_u8; 6]);
    let read = |name: &str| (name == "gfx/late.lmp").then(|| lmp.clone());
    let mut play = play();
    let shown = |path: &str| {
        let picture = HudItem::Picture {
            path: path.to_owned(),
            x: -1,
            y: 8,
        };
        hud(Anchor::Screen, vec![picture])
    };
    for path in ["gfx/late.lmp", "gfx/late", "gfx/late.TGA"] {
        assert!(layer(&mut play, &shown(path)).is_empty(), "{path}");
        assert!(play.add_picture(path, &read), "{path}");
        let out = layer(&mut play, &shown(path));
        assert_eq!(out[0].1, [([-1.0, 8.0], [3.0, 2.0])], "{path}");
        // One that is there is not read again.
        assert!(!play.add_picture(path, &read), "{path}");
    }
    let looked = core::cell::Cell::new(0);
    let counted = |name: &str| {
        looked.update(|times| times + 1);
        read(name)
    };
    assert!(!play.add_picture("gfx/none.lmp", &counted));
    let once = looked.take();
    assert!(once > 0);
    assert!(!play.add_picture("gfx/none.lmp", &counted));
    assert_eq!(looked.take(), 0);
    assert!(!play.add_picture("gfx/late.v2", &read));
}

// spec H2-27.2: a lowered title is drawn `(int)(height * down - height)` from the top, its rows above
// the top cut off, and not at all when none is shown
#[test]
fn lowered_titles_are_cropped_at_the_top() {
    let mut play = play();
    let lowered = |down: f32| HudItem::Lowered {
        path: "gfx/ranking.lmp".to_owned(),
        x: LmpX::At(64),
        down: Fraction::new(down),
    };
    let out = layer(
        &mut play,
        &hud(
            Anchor::Screen,
            vec![lowered(1.0), lowered(0.5), lowered(0.51), lowered(0.0)],
        ),
    );
    assert_eq!(
        out[0].1,
        [
            ([64.0, 0.0], [100.0, 20.0]),
            ([64.0, 0.0], [100.0, 10.0]),
            // `(int)(10.2 - 20)`: -9, the whole difference toward zero.
            ([64.0, 0.0], [100.0, 11.0])
        ]
    );
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(
        &Scene::default(),
        &hud(Anchor::Screen, vec![lowered(0.5)]),
        &bsp,
        &mut mesh,
        1.0,
    );
    let texture: Vec<[f32; 2]> = callback.flat.vertices.iter().map(|v| v.texture).collect();
    assert!(texture.contains(&[0.0, 0.5]) && texture.contains(&[1.0, 1.0]));
}

// spec H2-27.1: a big character is the font's cell `col*0.125, row*0.25`, 20 by 20, drawn only
// once the font is loaded
#[test]
fn big_characters_draw_their_cells() {
    let mut play = play();
    let big = HudItem::BigChar {
        x: 72,
        y: 60,
        cell: 10,
    };
    assert!(layer(&mut play, &hud(Anchor::Screen, vec![big.clone()])).is_empty());
    let mut font = 160_i32.to_le_bytes().to_vec();
    font.extend(80_i32.to_le_bytes());
    font.extend(core::iter::repeat_n(7_u8, 160 * 80));
    play.pics.add_hexen2_bigfont(&font, &palette()).unwrap();
    assert!(
        play.pics
            .add_hexen2_bigfont(&font[..20], &palette())
            .is_err()
    );
    let out = layer(&mut play, &hud(Anchor::Screen, vec![big.clone()]));
    assert_eq!(out[0].1, [([72.0, 60.0], [20.0, 20.0])]);
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(
        &Scene::default(),
        &hud(Anchor::Screen, vec![big]),
        &bsp,
        &mut mesh,
        1.0,
    );
    let texture: Vec<[f32; 2]> = callback.flat.vertices.iter().map(|v| v.texture).collect();
    assert!(texture.contains(&[0.25, 0.25]) && texture.contains(&[0.375, 0.5]));
}

// spec HUD-1.7: a character of the bar is tested against the screen's top once the bar places
// it, so the inventory row's at the bar's y -24 is drawn, and one is skipped only at the
// screen's y -8 or above
#[test]
fn bar_characters_are_off_screen_by_the_screens_y() {
    let mut play = play();
    let ch = |y| HudItem::Char { x: 8, y, ch: b'1' };
    let out = layer(
        &mut play,
        &hud(Anchor::Bar, vec![ch(-24), ch(-464), ch(-463)]),
    );
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].1,
        [([168.0, 432.0], [8.0, 8.0]), ([168.0, -7.0], [8.0, 8.0])]
    );
    // The deathmatch bar is at the left, tested the same way.
    let deathmatch = Hud {
        bar_layout: BarLayout::Across,
        ..hud(Anchor::Bar, vec![ch(-24), ch(-464), ch(-463)])
    };
    assert_eq!(
        layer(&mut play, &deathmatch)[0].1,
        [([8.0, 432.0], [8.0, 8.0]), ([8.0, -7.0], [8.0, 8.0])]
    );
    // QuakeSpasm tests its canvas's y, the bar's 24 lower, as its `Sbar_DrawCharacter` draws
    // at `y + 24`: a bar character is skipped at -32, and a centred one at -8 though the
    // canvas is 140 down the screen.
    play.look = Look::QuakeSpasm;
    let bar = layer(
        &mut play,
        &hud(Anchor::Bar, vec![ch(-24), ch(-32), ch(-31)]),
    );
    assert_eq!(
        bar[0].1,
        [([168.0, 432.0], [8.0, 8.0]), ([168.0, 425.0], [8.0, 8.0])]
    );
    let centred = layer(&mut play, &hud(Anchor::Centered, vec![ch(-8), ch(-7)]));
    assert_eq!(centred[0].1, [([168.0, 133.0], [8.0, 8.0])]);
}

// spec HUD-1.7: a character is 8 by 8 at its position from the 16 by 16 grid of `conchars`,
// a space and a character above the screen are not drawn
#[test]
fn characters_come_from_the_console_font() {
    let mut play = play();
    let ch = |x, y, ch| HudItem::Char { x, y, ch };
    let out = layer(
        &mut play,
        &hud(
            Anchor::Screen,
            vec![
                ch(10, 10, b'A'),
                ch(18, 10, b' '),
                ch(26, -8, b'B'),
                ch(26, -7, b'C'),
            ],
        ),
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0.pic, Some(2));
    assert_eq!(
        out[0].1,
        [([10.0, 10.0], [8.0, 8.0]), ([26.0, -7.0], [8.0, 8.0])]
    );
    // 'A' is 65: row 4, column 1 of the grid, each cell a 16th.
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(
        &Scene::default(),
        &hud(Anchor::Screen, vec![ch(0, 0, b'A')]),
        &bsp,
        &mut mesh,
        1.0,
    );
    let v = &callback.flat.vertices;
    assert_eq!(v[0].texture, [0.0625, 0.25]);
    assert_eq!(v[2].texture, [0.125, 0.3125]);
}

// spec HUD-1.5: a fill is a rectangle of the palette colour, untextured
#[test]
fn fills_are_palette_colours() {
    let mut play = play();
    let out = layer(
        &mut play,
        &hud(
            Anchor::Screen,
            vec![HudItem::Fill {
                x: 10,
                y: 20,
                w: 28,
                h: 4,
                color: 10,
            }],
        ),
    );
    assert_eq!(out[0].0.pic, None);
    assert_eq!(out[0].0.blend, FlatBlend::AlphaTest);
    assert_eq!(out[0].1, [([10.0, 20.0], [28.0, 4.0])]);
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(
        &Scene::default(),
        &hud(
            Anchor::Screen,
            vec![HudItem::Fill {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
                color: 10,
            }],
        ),
        &bsp,
        &mut mesh,
        1.0,
    );
    assert_eq!(
        callback.flat.vertices[0].color,
        [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 1.0]
    );
}

// spec VIEW-4.6: the blend is drawn over the whole view before the bar, unless its alpha is 0
#[test]
fn the_view_blend_comes_first_when_it_has_alpha() {
    let mut play = play();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let hud = hud(
        Anchor::Screen,
        vec![HudItem::Pic {
            name: "sbar".to_owned(),
            x: 0,
            y: 0,
        }],
    );
    let scene = Scene {
        blend: [1.0, 0.5, 0.0, 0.3],
        ..Scene::default()
    };
    let callback = play.frame(&scene, &hud, &bsp, &mut mesh, 1.0);
    assert_eq!(callback.flat.draws.len(), 2);
    assert_eq!(callback.flat.draws[0].pic, None);
    assert_eq!(callback.flat.draws[0].blend, FlatBlend::Blended);
    let [x, y] = callback.flat.vertices[2].position;
    assert_eq!([x, y], [640.0, 480.0]);
    assert_eq!(callback.flat.vertices[0].color, [1.0, 0.5, 0.0, 0.3]);
    let none = play.frame(&Scene::default(), &hud, &bsp, &mut mesh, 1.0);
    assert_eq!(none.flat.draws.len(), 1);
}

// spec REND-7.1: the frame's lights relight the mesh; the particles and the world's placement
// are carried
#[test]
fn a_frame_carries_the_lights_the_particles_and_the_world() {
    let mut play = play();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let scene = Scene {
        lights: vec![DynamicLight {
            origin: Vec3::new(0.0, 0.0, 3.0),
            radius: 5.0,
            minlight: 0.0,
            ..DynamicLight::default()
        }],
        particles: vec![SceneParticle {
            origin: Vec3::new(1.0, 2.0, 3.0),
            color: 4,
            ..SceneParticle::default()
        }],
        entities: vec![SceneEntity {
            model: ModelIndex::new(7),
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(!callback.lightmap.is_empty());
    assert_eq!(callback.particles.vertices.len(), 3);
    assert_eq!(callback.particles.texture, ParticleTexture::Quake);
    let hexen2 = Scene {
        particle_texture: ParticleTexture::Hexen2,
        ..scene.clone()
    };
    let drawn = play.frame(&hexen2, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(drawn.particles.texture, ParticleTexture::Hexen2);
    assert_eq!(
        drawn.particles.vertices[0].texture,
        [1.0, 0.0],
        "Hexen II's first corner"
    );
    assert_eq!(callback.placements.len(), 1);
    assert!(callback.placements[0].is_some());
    assert!(callback.models.draws.is_empty(), "no model 7");
    assert!(callback.weapon.draws.is_empty());
    assert_eq!(callback.view.screen, [640.0, 480.0]);
    assert_eq!(callback.view.fog.density, 0.0);
    let again = play.frame(&Scene::default(), &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(!again.lightmap.is_empty(), "the light left");
    let still = play.frame(&Scene::default(), &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(still.lightmap.is_empty());
}

// spec VIEW-6.9: GLQuake's look draws the scene's two views, the first on the even rows and
// the second on the odd, each from its own eye with its own particles; QuakeSpasm's draws one
#[test]
fn the_id_look_draws_two_views() {
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let eye = |x: f32, yaw: f32| StereoEye {
        origin: Vec3::new(x, 0.0, 10.0),
        angles: [0.0, yaw, 0.0],
    };
    let scene = Scene {
        view: Refdef {
            origin: Vec3::new(2.0, 0.0, 10.0),
            ..Refdef::default()
        },
        stereo: Some(Stereo {
            even: eye(0.0, -3.0),
            odd: eye(4.0, 3.0),
        }),
        particles: vec![SceneParticle {
            origin: Vec3::new(50.0, 2.0, 3.0),
            color: 4,
            ..SceneParticle::default()
        }],
        ..Scene::default()
    };
    let mut play = play();
    let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(callback.view.rows, Rows::Even);
    assert_eq!(callback.view.eye, Vec3::new(0.0, 0.0, 10.0));
    let second = callback.second.as_ref().unwrap();
    assert_eq!(second.view.rows, Rows::Odd);
    assert_eq!(second.view.eye, Vec3::new(4.0, 0.0, 10.0));
    assert_ne!(second.view.clip_from_world, callback.view.clip_from_world);
    assert_eq!(second.particles.len(), 3);
    let corners = |particles: &[ParticleVertex]| -> Vec<[f32; 3]> {
        particles.iter().map(|p| p.position).collect()
    };
    assert_ne!(
        corners(&second.particles),
        corners(&callback.particles.vertices),
        "each faces its eye"
    );
    assert_eq!(second.view.rect, callback.view.rect);
    play.look = Look::QuakeSpasm;
    let one = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(one.second.is_none());
    assert_eq!(one.view.rows, Rows::All);
    assert_eq!(one.view.eye, Vec3::new(2.0, 0.0, 10.0));
}

// spec REND-10.1: no fog without the key; `fog` read as density then red, green, blue, a
// shorter value setting the leading fields
#[test]
fn worldspawn_fog_is_read_like_sscanf() {
    let none = fog_parse_worldspawn(b"{ \"classname\" \"worldspawn\" }");
    assert_eq!(none, Fog::default());
    assert_eq!(none.density, 0.0);
    assert_eq!(none.color, [0.3; 3]);
    let full = fog_parse_worldspawn(b"{ \"fog\" \"0.05 0.1 0.2 0.3\" }");
    assert_eq!(full.density, 0.05);
    assert_eq!(full.color, [0.1, 0.2, 0.3]);
    let short = fog_parse_worldspawn(b"{ \"fog\" \"0.5 0.9\" }");
    assert_eq!(short.density, 0.5);
    assert_eq!(short.color, [0.9, 0.3, 0.3]);
    let stopped = fog_parse_worldspawn(b"{ \"fog\" \"0.5 x 0.9\" }");
    assert_eq!((stopped.density, stopped.color), (0.5, [0.3; 3]));
    // Only the worldspawn, the first entity, is read.
    let later = fog_parse_worldspawn(b"{ \"classname\" \"worldspawn\" } { \"fog\" \"0.5\" }");
    assert_eq!(later.density, 0.0);
}

// spec REND-10.2: `Fog_Update` with a time fades from the values in force over that time; with
// 0 it sets them at once
// spec REND-10.3: the fade is `f * old + (1 - f) * new`, the colour clamped and rounded to a
// 255th
#[test]
fn fog_fades_over_its_time() {
    let fog = |density, grey| Fog {
        color: [grey; 3],
        density,
    };
    // What `at` returns: the grey rounded to a 255th.
    let seen = |density, grey: f32| Fog {
        color: [(grey * 255.0).round() / 255.0; 3],
        density,
    };
    let mut state = FogState::new(fog(0.0, 0.0));
    state.update(fog(1.0, 1.0), 0.0, 5.0);
    assert_eq!(state.at(5.0), seen(1.0, 1.0));
    state.update(fog(0.0, 0.0), 2.0, 10.0);
    assert_eq!(state.at(10.0), seen(1.0, 1.0));
    assert_eq!(state.at(11.0), seen(0.5, 0.5));
    assert_eq!(state.at(11.5), seen(0.25, 0.25));
    assert_eq!(state.at(12.0), seen(0.0, 0.0));
    assert_eq!(state.at(20.0), seen(0.0, 0.0));
    // A fade started during a fade starts from where it has got to.
    state.update(fog(1.0, 1.0), 2.0, 30.0);
    state.update(fog(0.0, 0.0), 1.0, 31.0);
    assert_eq!(state.at(31.0), seen(0.5, 0.5));
    assert_eq!(state.at(31.5), seen(0.25, 0.25));
    // The colour is clamped and rounded to the nearest 255th; the density is not.
    state.update(fog(2.0, 2.0), 0.0, 40.0);
    assert_eq!(state.at(40.0), seen(2.0, 1.0));
    state.update(fog(0.001, 0.001), 0.0, 40.0);
    assert_eq!(state.at(40.0), seen(0.001, 0.0));
    state.update(fog(0.0, 0.5), 0.0, 40.0);
    assert_eq!(state.at(40.0).color, [128.0 / 255.0; 3]);
}

// spec REND-10.6: `fog <density>` sets the density at once, a negative one as 0, and keeps the
// colour last set, each channel within 0 to 1, ending a fade in progress
#[test]
fn the_fog_command_sets_the_density_and_keeps_the_colour() {
    let blue = Fog {
        color: [0.5, 0.5, 0.7],
        density: 0.03,
    };
    let mut state = FogState::new(blue);
    assert_eq!(state.command(&[0.0], 1.0), None);
    assert_eq!(state.at(1.0).density, 0.0);
    assert_eq!(state.at(1.0).color, FogState::new(blue).at(1.0).color);
    assert_eq!(state.command(&[-2.0], 1.0), None);
    assert_eq!(state.at(1.0).density, 0.0);
    // A worldspawn's colour out of range is clamped, so a fade after starts from the clamped one.
    let mut wild = FogState::new(Fog {
        color: [2.0, -1.0, 0.5],
        density: 0.03,
    });
    assert_eq!(wild.command(&[0.0], 1.0), None);
    wild.update(
        Fog {
            color: [0.0; 3],
            density: 0.0,
        },
        2.0,
        1.0,
    );
    let [red, green, blue] = wild.at(2.0).color;
    assert_eq!(
        [red, green, blue],
        [0.5, 0.0, 0.25].map(|c: f32| (c * 255.0).round() / 255.0)
    );
    state.update(Fog::default(), 4.0, 2.0);
    assert_eq!(state.command(&[0.5], 3.0), None);
    let grey = FogState::new(Fog::default()).at(3.0).color;
    assert_eq!(
        state.at(3.0),
        Fog {
            color: grey,
            density: 0.5
        }
    );
}

// spec REND-4.13: a player entity wearing colours is drawn with its slot's translated skin,
// sent each frame and remade only when its model, skin or colours change; heads and
// non-players keep theirs
#[test]
fn players_wear_their_slots_translated_skins() {
    let mut play = play();
    let bytes = mdl(&MdlSpec {
        skins: vec![SkinSpec::Single(
            core::iter::once(0).chain([16; 15]).collect(),
        )],
        ..MdlSpec::default()
    });
    play.load_models(
        &[String::new(), "progs/player.mdl".to_owned()],
        &|name| name.ends_with(".mdl").then(|| bytes.clone()),
        &|name| name.ends_with(".mdl").then_some(0),
    )
    .unwrap();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let entity = |entity, colormap| SceneEntity {
        entity: EntitySlot::new(entity),
        model: ModelIndex::new(1),
        colormap,
        ..SceneEntity::default()
    };
    let mut scene = Scene {
        maxclients: 2,
        colors: vec![0, 0x40],
        entities: vec![entity(2, 2), entity(1, 0), entity(3, 3)],
        ..Scene::default()
    };
    let skins = play.skins.len();
    let first = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let drawn: Vec<usize> = first.models.draws.iter().map(|d| d.skin).collect();
    assert_eq!(drawn, [skins + 1, 0, 0]);
    assert_eq!(first.player_skins.len(), 1);
    let worn = &first.player_skins[0];
    assert_eq!(worn.slot.get(), 1);
    assert_eq!(
        (worn.key.model, worn.key.skin, worn.key.colors),
        (1, 0, 0x40)
    );
    assert_eq!(worn.image.rgba[4], palette().rgba(64)[0]);
    // Each frame sends the slot's skin, so a renderer made later or a frame not painted
    // catches up; unchanged colours send the same image, not a new translation.
    let again = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(again.models.draws[0].skin, skins + 1);
    assert_eq!(again.player_skins.len(), 1);
    assert!(std::sync::Arc::ptr_eq(
        &again.player_skins[0].image,
        &worn.image
    ));
    scene.colors[1] = 0x50;
    let changed = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(changed.player_skins[0].key.colors, 0x50);
    assert_eq!(changed.player_skins[0].image.rgba[4], palette().rgba(80)[0]);
}

// spec REND-13.23: a translated skin adds the glow of the model's skin drawn, when it has
// one; a QuakeWorld texture adds none
#[test]
fn a_translated_skin_keeps_the_skins_glow() {
    let mut play = play();
    let glowing = |texel| {
        mdl(&MdlSpec {
            skins: vec![SkinSpec::Single(
                [16; 15]
                    .into_iter()
                    .chain(core::iter::once(texel))
                    .collect(),
            )],
            ..MdlSpec::default()
        })
    };
    let (bright, plain) = (glowing(230), glowing(16));
    play.load_models(
        &[
            String::new(),
            "progs/player.mdl".to_owned(),
            "progs/plain.mdl".to_owned(),
        ],
        &|name| match name {
            "progs/player.mdl" => Some(bright.clone()),
            "progs/plain.mdl" => Some(plain.clone()),
            _ => None,
        },
        &|name| name.ends_with(".mdl").then_some(0),
    )
    .unwrap();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::QuakeSpasm).unwrap();
    let entity = |entity, model| SceneEntity {
        entity: EntitySlot::new(entity),
        model: ModelIndex::new(model),
        colormap: i32::try_from(entity).unwrap(),
        ..SceneEntity::default()
    };
    let scene = Scene {
        maxclients: 2,
        colors: vec![0x40, 0x40],
        entities: vec![entity(1, 1), entity(2, 2)],
        ..Scene::default()
    };
    let frame = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let splits: Vec<bool> = play.skin_splits.iter().map(Option::is_some).collect();
    assert_eq!(splits, [true, false]);
    let glows: Vec<Option<usize>> = frame.player_skins.iter().map(|s| s.key.glow).collect();
    assert_eq!(glows, [Some(0), None]);
}

// spec QW-25.7: a QuakeWorld player's entity wears its colormap's slot's texture, made again
// only for a new upload, and as one level
// spec REND-4.14: under `gl_nocolors` no player wears colours
#[test]
fn quakeworld_players_wear_their_textures() {
    let mut play = play();
    let bytes = mdl(&MdlSpec {
        skins: vec![SkinSpec::Single(
            core::iter::once(0).chain([16; 15]).collect(),
        )],
        ..MdlSpec::default()
    });
    play.load_models(
        &[String::new(), "progs/player.mdl".to_owned()],
        &|name| name.ends_with(".mdl").then(|| bytes.clone()),
        &|name| name.ends_with(".mdl").then_some(0),
    )
    .unwrap();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let texture = |upload| qs_client::PlayerTexture {
        source: qs_client::SkinSource::Base,
        colors: 0x40,
        mip: 0,
        upload: qs_client::TextureUpload::new(upload),
    };
    let mut scene = Scene {
        wearing: qs_client::Wearing::Textures(vec![None, Some(texture(1))]),
        entities: vec![SceneEntity {
            entity: EntitySlot::new(2),
            model: ModelIndex::new(1),
            colormap: 2,
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let first = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(first.player_skins.len(), 1);
    let worn = &first.player_skins[0];
    assert_eq!(worn.slot.get(), 1);
    assert_eq!(worn.levels, crate::SkinLevels::Single);
    assert_eq!((worn.image.width, worn.image.height), (512, 256));
    let again = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(std::sync::Arc::ptr_eq(
        &again.player_skins[0].image,
        &worn.image
    ));
    scene.wearing = qs_client::Wearing::Textures(vec![None, Some(texture(2))]);
    let remade = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(!std::sync::Arc::ptr_eq(
        &remade.player_skins[0].image,
        &worn.image
    ));
    play.colors = crate::PlayerColors::Off;
    let off = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(off.player_skins.is_empty());
}

// spec H2-22.9: a Hexen II player's entity on a class model, with a colormap, wears its slot's
// class skin: the texels of the class it names, scaled from this model's skin size to 512 by
// 256 shifted down by gl_playermip, through its class's table, as one level, made again when
// the mip changes; another model, colormap 0, a class-0 slot or no gfx/player.lmp wear none
#[test]
fn hexen2_players_wear_their_class_colours() {
    use qs_client::{ClassSkin, Wearing};
    let mut play = play();
    play.model_game = crate::ModelGame::Hexen2;
    let skin = |texel| {
        mdl(&MdlSpec {
            skins: vec![SkinSpec::Single(
                core::iter::once(0).chain([texel; 15]).collect(),
            )],
            ..MdlSpec::default()
        })
    };
    let (paladin, crusader) = (skin(20), skin(30));
    // Paladin's shirt row marks 20, colour 4 moves it to 99; the crusader's marks 30 to 77.
    let mut lmp = vec![255_u8; 43 * 256];
    lmp[29 * 256 + 20] = 0;
    lmp[34 * 256 + 20] = 99;
    lmp[256 + 30] = 0;
    lmp[6 * 256 + 30] = 77;
    let names = [
        String::new(),
        "models/paladin.mdl".to_owned(),
        "models/crusader.mdl".to_owned(),
        "models/other.mdl".to_owned(),
    ];
    let read = |name: &str| match name {
        "models/paladin.mdl" | "models/other.mdl" => Some(paladin.clone()),
        "models/crusader.mdl" => Some(crusader.clone()),
        "gfx/player.lmp" => Some(lmp.clone()),
        _ => None,
    };
    play.load_models(&names, &read, &|_| Some(0)).unwrap();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let entity = |entity, model, colormap| SceneEntity {
        entity: EntitySlot::new(entity),
        model: ModelIndex::new(model),
        colormap,
        ..SceneEntity::default()
    };
    let class = |class, texels| Some(ClassSkin { class, texels });
    let mut scene = Scene {
        maxclients: 3,
        colors: vec![0x40, 0x40, 0x40],
        wearing: Wearing::Classes(vec![class(1, 1), class(2, 2), None]),
        entities: vec![entity(1, 1, 1), entity(2, 2, 2), entity(3, 1, 3)],
        ..Scene::default()
    };
    // The second texel of the first row: 512 wide from 4, so x 128.
    let texel = |image: &crate::Image| image.rgba[128 * 4];
    let first = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let worn: Vec<(usize, u8)> = first
        .player_skins
        .iter()
        .map(|s| (s.slot.get(), texel(&s.image)))
        .collect();
    assert_eq!(
        worn,
        [(0, palette().rgba(99)[0]), (1, palette().rgba(77)[0])]
    );
    let skin = &first.player_skins[0];
    assert_eq!(skin.levels, crate::SkinLevels::Single);
    assert_eq!((skin.image.width, skin.image.height), (512, 256));
    // Slot 2 draws the paladin's texels by the crusader's table, which leaves 20.
    scene.wearing = Wearing::Classes(vec![class(1, 1), class(2, 1), None]);
    let other = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(texel(&other.player_skins[1].image), palette().rgba(20)[0]);
    play.player_mip = 1;
    let shrunk = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let image = &shrunk.player_skins[0].image;
    assert_eq!((image.width, image.height), (256, 128));
    for (entities, why) in [
        (vec![entity(1, 3, 1)], "another model"),
        (vec![entity(1, 1, 0)], "colormap 0"),
        (vec![entity(3, 1, 3)], "a class-0 slot"),
    ] {
        scene.entities = entities;
        let none = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
        assert!(none.player_skins.is_empty(), "{why}");
    }
    let read = |name: &str| (name != "gfx/player.lmp").then(|| paladin.clone());
    play.load_models(&names, &read, &|_| Some(0)).unwrap();
    scene.entities = vec![entity(1, 1, 1)];
    let missing = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(missing.player_skins.is_empty());
}

// spec REND-8.1: the worldspawn's `skyfog` is the fog's share of the sky
// spec REND-8.2: the skybox the worldspawn names is read through the game's files and given
// to the renderer; a map naming none, or one with no face, keeps the layers
#[test]
fn the_worldspawn_sets_the_sky() {
    let read = |name: &str| (name == "gfx/env/cloudsdn.tga").then(|| solid([1, 1], [1; 4]));
    let mut named = Play::new(palette(), pics(), br#"{ "sky" "clouds" "skyfog" "0.2" }"#);
    assert_eq!(named.skyfog, 0.2);
    assert!(named.assets().skybox.is_none(), "not read yet");
    named.load_sky(&read);
    assert_eq!(named.assets().skybox.unwrap().size(), [1, 1]);
    let mut missing = Play::new(palette(), pics(), br#"{ "sky" "gone" }"#);
    missing.load_sky(&read);
    assert!(missing.assets().skybox.is_none());
    let mut plain = play();
    assert_eq!(plain.skyfog, 0.5);
    plain.load_sky(&read);
    assert!(plain.assets().skybox.is_none());
}

// spec QW-14.8: a model list read again replaces the models, skins and sprite frames read
// before, as a QuakeWorld client's list arrives after its level was loaded with none
#[test]
fn a_model_list_read_again_replaces_the_one_before() {
    let alias = mdl(&MdlSpec::default());
    let sprite = spr(&SprSpec::default());
    let names = [
        String::new(),
        "progs/ogre.mdl".to_owned(),
        "progs/s_explod.spr".to_owned(),
    ];
    let read = |name: &str| match name {
        "progs/ogre.mdl" => Some(alias.clone()),
        "progs/s_explod.spr" => Some(sprite.clone()),
        _ => None,
    };
    let mut play = play();
    play.load_models(&[], &read, &|_| None).unwrap();
    assert!(play.models.is_empty());
    play.load_models(&names, &read, &|_| None).unwrap();
    let once = play.assets();
    let (skins, glows, frames) = (once.skins.len(), once.skin_splits.len(), once.frames.len());
    assert!(skins > 0 && frames > 0, "{skins} skins, {frames} frames");
    play.load_models(&names, &read, &|_| None).unwrap();
    let again = play.assets();
    assert_eq!(play.models.len(), names.len());
    assert_eq!(
        (
            again.skins.len(),
            again.skin_splits.len(),
            again.frames.len()
        ),
        (skins, glows, frames)
    );
    play.load_models(&[], &read, &|_| None).unwrap();
    let none = play.assets();
    assert!(none.skins.is_empty() && none.skin_splits.is_empty() && none.frames.is_empty());
}

// spec REND-12.1: with MD5 models on, an `.mdl` is drawn as `<stem>.md5mesh` when it is
// found and the `.mdl` is not on an earlier search-path element; off, or with no MD5
// model, the `.mdl` is drawn
#[test]
fn md5_models_replace_their_mdl() {
    let alias = mdl(&MdlSpec::default());
    let mesh = md5mesh(&Md5Spec {
        frames: None,
        ..Md5Spec::default()
    });
    let names = [String::new(), "progs/ogre.mdl".to_owned()];
    let kind = |md5_models: bool, mdl_rank: Option<usize>, md5_rank: Option<usize>| {
        let mut play = play();
        play.md5_models = md5_models;
        let read = |name: &str| match name {
            "progs/ogre.mdl" => mdl_rank.map(|_| alias.clone()),
            "progs/ogre.md5mesh" => md5_rank.map(|_| mesh.clone()),
            _ => None,
        };
        let rank = |name: &str| match name {
            "progs/ogre.mdl" => mdl_rank,
            "progs/ogre.md5mesh" => md5_rank,
            _ => None,
        };
        play.load_models(&names, &read, &rank).unwrap();
        match &play.models[1] {
            Model::Alias(..) => "mdl",
            Model::Md5(..) => "md5",
            _ => "other",
        }
    };
    assert_eq!(kind(true, Some(1), Some(1)), "md5", "the same element");
    assert_eq!(kind(true, Some(2), Some(1)), "md5", "the MD5 earlier");
    assert_eq!(kind(true, Some(0), Some(1)), "mdl", "the .mdl earlier");
    assert_eq!(kind(true, None, Some(0)), "md5", "no .mdl");
    assert_eq!(kind(true, Some(0), None), "mdl", "no MD5");
    assert_eq!(kind(false, Some(1), Some(1)), "mdl", "MD5 models off");
}

// spec REND-12.3: an MD5 entity is drawn as an alias model, a run per part with its skin
#[test]
fn md5_entities_are_drawn_with_their_skins() {
    let mut play = play();
    let mesh = md5mesh(&Md5Spec {
        frames: None,
        ..Md5Spec::default()
    });
    play.load_models(
        &[String::new(), "progs/ogre.mdl".to_owned()],
        &|name| (name == "progs/ogre.md5mesh").then(|| mesh.clone()),
        &|name| (name == "progs/ogre.md5mesh").then_some(0),
    )
    .unwrap();
    assert_eq!(play.skins.len(), 1, "the white skin of a part with none");
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let scene = Scene {
        entities: vec![SceneEntity {
            entity: EntitySlot::new(5),
            model: ModelIndex::new(1),
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(callback.models.draws.len(), 1);
    assert_eq!(callback.models.draws[0].skin, 0);
    assert_eq!(callback.models.draws[0].count, 3);
    assert_eq!(callback.models.vertices.len(), 3);
}

// spec REND-12.1: an MD5 model that does not read leaves its `.mdl`; with no `.mdl` it is an
// error naming the file
#[test]
fn an_md5_model_that_does_not_read_leaves_its_mdl() {
    let alias = mdl(&MdlSpec::default());
    let load = |with_mdl: bool| {
        let mut play = play();
        let read = |name: &str| match name {
            "progs/ogre.mdl" => with_mdl.then(|| alias.clone()),
            "progs/ogre.md5mesh" => Some(b"MD5V broken".to_vec()),
            _ => None,
        };
        let names = [String::new(), "progs/ogre.mdl".to_owned()];
        play.load_models(&names, &read, &|_| Some(0))
            .map(|()| matches!(play.models[1], Model::Alias(..)))
    };
    assert_eq!(load(true), Ok(true));
    assert!(
        matches!(load(false), Err(PlayError::Model(ref m)) if m.starts_with("progs/ogre.md5mesh"))
    );
}

// spec CON-3.2: the console's background across the screen with its top at `lines - height`,
// blended with no alpha test at `1.2 * lines / (height * 3 / 4)` while it is at most three
// quarters of the screen, so it shows as it slides; above that, opaque and alpha tested
#[test]
fn the_console_background_shows_while_it_slides() {
    let mut play = play();
    let back = |lines| Hud {
        console: vec![Placed {
            anchor: Anchor::Screen,
            item: HudItem::ConsoleBack {
                lines,
                height: 480,
                forced: ConsoleHold::Sliding,
            },
        }],
        ..Hud::default()
    };
    let half = layer(&mut play, &back(240));
    let (draw, quads) = half.last().unwrap();
    assert_eq!(draw.blend, FlatBlend::Blended, "translucent while sliding");
    assert_eq!(quads[0], ([0.0, -240.0], [640.0, 480.0]));
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let callback = play.frame(&Scene::default(), &back(120), &bsp, &mut mesh, 1.0);
    let last = callback.flat.draws.last().unwrap();
    let first = usize::try_from(last.first).unwrap();
    let alpha = callback.flat.vertices[first].color[3];
    assert!((alpha - 1.2 * 120.0 / 360.0).abs() < 1e-6, "{alpha}");
    let full = layer(&mut play, &back(400));
    assert_eq!(
        full.last().unwrap().0.blend,
        FlatBlend::AlphaTest,
        "opaque past three quarters"
    );
}

// spec REND-13.10: in QuakeSpasm's look the menus' 320 by 200 canvas is centred both ways and
// the bar's at the bottom centre, each at scale 1, the fade is 0.5 and the console background
// 0.5 unless it is forced up
#[test]
fn quakespasm_draws_its_canvases() {
    let mut play = play();
    play.look = Look::QuakeSpasm;
    play.screen = [1280, 800];
    let sbar = HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    };
    let menu = layer(&mut play, &hud(Anchor::Centered, vec![sbar.clone()]));
    assert_eq!(menu[0].1, [([480.0, 300.0], [320.0, 24.0])]);
    let bar = layer(&mut play, &hud(Anchor::Bar, vec![sbar]));
    assert_eq!(bar[0].1, [([480.0, 776.0], [320.0, 24.0])]);
    assert_eq!(Look::QuakeSpasm.fade_alpha(), 0.5);
    assert_eq!(Look::GlQuake.fade_alpha(), 0.8);
    assert_eq!(
        Look::QuakeSpasm.console_alpha(400, 800, ConsoleHold::Sliding, &Canvases::default()),
        0.5
    );
    assert_eq!(
        Look::QuakeSpasm.console_alpha(800, 800, ConsoleHold::Sliding, &Canvases::default()),
        0.5,
        "full height, not forced"
    );
    assert_eq!(
        Look::QuakeSpasm.console_alpha(400, 800, ConsoleHold::Forced, &Canvases::default()),
        1.0
    );
    assert!(
        (Look::GlQuake.console_alpha(240, 480, ConsoleHold::Sliding, &Canvases::default()) - 0.8)
            .abs()
            < 1e-6
    );
}

// spec REND-13.14: QuakeSpasm's look raises the whole frame to gamma and leaves the blend table
// at 1; GLQuake's leaves the frame and builds the blend table with it
#[test]
fn gamma_goes_to_the_frame_or_the_blend_by_look() {
    assert_eq!(Look::QuakeSpasm.frame_gamma(0.7), 0.7);
    assert_eq!(Look::QuakeSpasm.blend_gamma(0.7), 1.0);
    assert_eq!(Look::GlQuake.frame_gamma(0.7), 1.0);
    assert_eq!(Look::GlQuake.blend_gamma(0.7), 0.7);
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    for (look, framed) in [(Look::QuakeSpasm, 0.6), (Look::GlQuake, 1.0)] {
        let mut play = play();
        play.look = look;
        play.gamma = 0.6;
        let mut mesh = MapMesh::build(&bsp, &palette(), look).unwrap();
        let callback = play.frame(&Scene::default(), &Hud::default(), &bsp, &mut mesh, 1.0);
        assert_eq!(callback.view.gamma, framed, "{look:?}");
    }
}

// spec REND-13.14: QuakeSpasm's look multiplies the frame by contrast held to 1 to 2;
// GLQuake's has none
#[test]
fn contrast_goes_to_the_frame_in_quakespasms_look() {
    for (contrast, held) in [(0.5, 1.0), (1.5, 1.5), (3.0, 2.0)] {
        assert_eq!(
            Look::QuakeSpasm.frame_contrast(contrast),
            held,
            "{contrast}"
        );
        assert_eq!(Look::GlQuake.frame_contrast(contrast), 1.0);
    }
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    for (look, framed) in [(Look::QuakeSpasm, 1.5), (Look::GlQuake, 1.0)] {
        let mut play = play();
        play.look = look;
        play.contrast = 1.5;
        let mut mesh = MapMesh::build(&bsp, &palette(), look).unwrap();
        let callback = play.frame(&Scene::default(), &Hud::default(), &bsp, &mut mesh, 1.0);
        assert_eq!(callback.view.contrast, framed, "{look:?}");
    }
}

// spec REND-1.16: a brush entity is placed behind the world by default, as GLQuake draws it
// with the option; the world is always as drawn
#[test]
fn a_brush_entity_is_placed_behind_by_default() {
    let lighting = samples(&[50]);
    let world = bsp(&MapSpec::default(), &lighting);
    let palette = palette();
    let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
    let lift = Placement {
        model: 0,
        origin: Vec3::new(0.0, 0.0, 5.0),
        angles: [0.0; 3],
    };
    builder.add(&world, &[Placement::WORLD, lift]).unwrap();
    let mut mesh = builder.finish();
    let mut play = play();
    play.models = vec![Model::None, Model::Submodel(1)];
    let scene = Scene {
        entities: vec![SceneEntity {
            model: ModelIndex::new(1),
            origin: Vec3::new(0.0, 0.0, 9.0),
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let depths = |play: &mut Play, mesh: &mut MapMesh| {
        play.frame(&scene, &Hud::default(), &world, mesh, 1.0)
            .placements
            .iter()
            .map(|p| p.map(|p| p.depth))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        depths(&mut play, &mut mesh),
        [Some(ModelDepth::AsDrawn), Some(ModelDepth::Behind)]
    );
    play.zfix = ModelDepth::AsDrawn;
    assert_eq!(
        depths(&mut play, &mut mesh),
        [Some(ModelDepth::AsDrawn), Some(ModelDepth::AsDrawn)]
    );
    let placed = play
        .frame(&scene, &Hud::default(), &world, &mut mesh, 1.0)
        .placements[1]
        .unwrap();
    assert_eq!(placed.matrix[3], [0.0, 0.0, 9.0, 1.0], "moved, not shifted");
}

/// Play with one alias model, `progs/player.mdl`, at index 1.
fn play_with_alias() -> Play {
    let mut play = play();
    let bytes = mdl(&MdlSpec::default());
    play.load_models(
        &[String::new(), "progs/player.mdl".to_owned()],
        &|name| name.ends_with(".mdl").then(|| bytes.clone()),
        &|name| name.ends_with(".mdl").then_some(0),
    )
    .unwrap();
    play
}

// spec REND-14.1: an alias entity with an alpha below 1 is the alpha pass's, its vertices
// carrying the alpha; one at ENTALPHA_ZERO is not drawn; the default is the opaque pass's
// spec REND-14.2: the alpha is ENTALPHA_DECODE's, the weapon's from the client data
#[test]
fn alias_entities_by_their_alpha() {
    let mut play = play_with_alias();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let entity = |alpha| SceneEntity {
        entity: EntitySlot::new(5),
        model: ModelIndex::new(1),
        alpha: EntAlpha::from_byte(alpha),
        ..SceneEntity::default()
    };
    let scene = Scene {
        entities: vec![entity(0), entity(128), entity(1)],
        view: Refdef {
            weapon: Weapon {
                model: ModelIndex::new(1),
                ..Weapon::default()
            },
            ..Refdef::default()
        },
        weapon_alpha: EntAlpha::from_byte(255),
        ..Scene::default()
    };
    let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let passes: Vec<EntityPass> = callback.models.draws.iter().map(|d| d.pass).collect();
    assert_eq!(
        passes,
        [EntityPass::Opaque, EntityPass::Alpha],
        "the invisible one is not drawn"
    );
    let second = callback.models.draws[1];
    let alpha = callback.models.vertices[usize::try_from(second.first).unwrap()].alpha;
    assert!((alpha - 127.0 / 254.0).abs() < 1e-6, "{alpha}");
    assert_eq!(
        callback.weapon.draws[0].pass,
        EntityPass::Opaque,
        "255 decodes to 1"
    );
}

// spec REND-14.3: an alias model's vertices are scaled about its origin by its scale, after
// the turn
#[test]
fn alias_entities_by_their_scale() {
    let mut play = play_with_alias();
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let mut at = |scale| {
        let scene = Scene {
            entities: vec![SceneEntity {
                entity: EntitySlot::new(5),
                model: ModelIndex::new(1),
                origin: Vec3::new(100.0, 0.0, 0.0),
                scale: EntScale::from_byte(scale),
                ..SceneEntity::default()
            }],
            ..Scene::default()
        };
        let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
        callback
            .models
            .vertices
            .iter()
            .map(|v| v.position)
            .collect::<Vec<_>>()
    };
    let one = at(16);
    let two = at(32);
    for (a, b) in one.iter().zip(&two) {
        for axis in 0..3 {
            let origin = [100.0, 0.0, 0.0][axis];
            assert!(((b[axis] - origin) - 2.0 * (a[axis] - origin)).abs() < 1e-4);
        }
    }
}

// spec REND-14.2: a brush entity's alpha is its placement's when it is not the default; its
// pass the alpha pass's below 1
// spec REND-14.3: and its axes scaled by its scale
#[test]
fn brush_entities_by_their_alpha_and_scale() {
    let lighting = samples(&[50]);
    let world = bsp(&MapSpec::default(), &lighting);
    let palette = palette();
    let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
    builder
        .add(&world, &[Placement::WORLD, Placement::WORLD])
        .unwrap();
    let mut mesh = builder.finish();
    let mut play = play();
    play.models = vec![Model::None, Model::Submodel(1)];
    let mut placed = |alpha, scale| {
        let scene = Scene {
            entities: vec![SceneEntity {
                model: ModelIndex::new(1),
                alpha: EntAlpha::from_byte(alpha),
                scale: EntScale::from_byte(scale),
                ..SceneEntity::default()
            }],
            ..Scene::default()
        };
        play.frame(&scene, &Hud::default(), &world, &mut mesh, 1.0)
            .placements[1]
            .unwrap()
    };
    let plain = placed(0, 16);
    assert_eq!(plain.alpha, None);
    assert_eq!(plain.pass(), EntityPass::Opaque);
    let half = placed(128, 16);
    assert!((half.alpha.unwrap() - 127.0 / 254.0).abs() < 1e-6);
    assert_eq!(half.pass(), EntityPass::Alpha);
    assert_eq!(
        placed(255, 16).pass(),
        EntityPass::Opaque,
        "an own alpha of 1"
    );
    let doubled = placed(0, 32);
    assert_eq!(doubled.matrix[0][0], 2.0 * plain.matrix[0][0]);
    assert_eq!(
        doubled.matrix[3], plain.matrix[3],
        "the origin is not scaled"
    );
}

/// The points of a `step` grid over `play`'s screen that a backtile quad of its 2D layer for
/// `hud` covers, and the backtile quads.
fn backtiled(play: &mut Play, hud: &Hud, step: i32) -> (Vec<[i32; 2]>, Vec<Quad>) {
    play.pics.add(
        "backtile",
        Image {
            width: 64,
            height: 64,
            rgba: vec![7; 64 * 64 * 4],
        },
    );
    let backtile = play.pics.get("backtile").unwrap().0;
    let quads: Vec<Quad> = layer(play, hud)
        .into_iter()
        .filter(|(draw, _)| draw.pic == Some(backtile))
        .flat_map(|(_, quads)| quads)
        .collect();
    let [width, height] = play.screen;
    let mut covered = Vec::new();
    for y in (0..height).step_by(usize::try_from(step).unwrap()) {
        for x in (0..width).step_by(usize::try_from(step).unwrap()) {
            let (px, py) = (
                f32::from(i16::try_from(x).unwrap()) + 0.5,
                f32::from(i16::try_from(y).unwrap()) + 0.5,
            );
            if quads
                .iter()
                .any(|([qx, qy], [w, h])| px >= *qx && px < qx + w && py >= *qy && py < qy + h)
            {
                covered.push([x, y]);
            }
        }
    }
    (covered, quads)
}

// spec VIEW-6.7: GLQuake's look tiles the backtile around a view smaller than the screen and
// across the bar's rows under a status bar, never over the view, in tiles of at most 64
#[test]
fn glquake_tiles_around_a_small_view_and_behind_the_bar() {
    let mut play = play();
    play.screen = [640, 480];
    let sbar = HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    };
    let mut small = hud(Anchor::Bar, vec![sbar]);
    small.view_size = ViewSize::Playing(50.0);
    let (covered, quads) = backtiled(&mut play, &small, 16);
    // The view is [160, 96, 320, 240] (VIEW-6.4).
    let inside = |[x, y]: [i32; 2]| (160..480).contains(&x) && (96..336).contains(&y);
    assert!(covered.iter().all(|&p| !inside(p)));
    assert_eq!(
        covered.len(),
        40 * 30 - 20 * 15,
        "everything else, the bar's rows too"
    );
    assert!(quads.iter().all(|(_, [w, h])| *w <= 64.0 && *h <= 64.0));
    // A full view at 100 leaves only the bar's rows; with no bar drawn, nothing.
    let mut full = hud(
        Anchor::Bar,
        vec![HudItem::Pic {
            name: "sbar".to_owned(),
            x: 0,
            y: 0,
        }],
    );
    let (covered, _) = backtiled(&mut play, &full, 16);
    assert_eq!(covered.len(), 40 * 3);
    assert!(covered.iter().all(|&[_, y]| y >= 432));
    full.bar.clear();
    assert!(backtiled(&mut play, &full, 16).0.is_empty());
    // A full screen at 120: nothing.
    full.view_size = ViewSize::Playing(120.0);
    assert!(backtiled(&mut play, &full, 16).0.is_empty());
}

// spec H2-23.9: Hexen II's `SCR_TileClear` on a screen wider than 320 tiles everything outside
// the view to the screen's foot, under its bar too, even a view at the top; at 320 wide it stops
// above the bar, as Quake's does
#[test]
fn hexen2_tiles_under_its_bar_on_a_wide_screen() {
    let mut play = play();
    for (size, full) in [(50.0, false), (100.0, true)] {
        for screen in [[640, 480], [320, 200]] {
            play.screen = screen;
            let mut hexen2 = hud(Anchor::Bar, Vec::new());
            hexen2.bar_layout = BarLayout::Hexen2;
            hexen2.view_size = ViewSize::Playing(size);
            let [x, y, w, h] = play.view_rect(&hexen2);
            let foot = if screen[0] > 320 {
                screen[1]
            } else {
                screen[1] - play.bar_lines(&hexen2)
            };
            let (covered, _) = backtiled(&mut play, &hexen2, 8);
            let outside = |[px, py]: [i32; 2]| {
                py < foot && !((x..x + w).contains(&px) && (y..y + h).contains(&py))
            };
            let [width, height] = screen;
            let expected: Vec<[i32; 2]> = (0..height)
                .step_by(8)
                .flat_map(|py| (0..width).step_by(8).map(move |px| [px, py]))
                .filter(|&p| outside(p))
                .collect();
            // A full view at 320 leaves nothing to tile; wide, the bar's sides stay.
            assert_eq!(
                expected.is_empty(),
                full && screen[0] == 320,
                "{size} on {screen:?}"
            );
            assert_eq!(covered, expected, "{size} on {screen:?}");
        }
    }
}

// spec VIEW-6.7: QuakeSpasm's look leaves no bar rows and tiles only around the view; it draws
// no status bar in an intermission
#[test]
fn quakespasm_tiles_around_the_view_alone() {
    let mut play = play();
    play.look = Look::QuakeSpasm;
    play.screen = [640, 480];
    let sbar = HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    };
    let mut small = hud(Anchor::Bar, vec![sbar]);
    small.view_size = ViewSize::Playing(50.0);
    let (covered, _) = backtiled(&mut play, &small, 16);
    // The view is [160, 120, 320, 240] (VIEW-6.4).
    assert_eq!(covered.len(), 40 * 30 - 20 * 15);
    assert!(
        covered
            .iter()
            .all(|&[x, y]| !((160..480).contains(&x) && (120..360).contains(&y)))
    );
    small.view_size = ViewSize::Playing(100.0);
    assert!(backtiled(&mut play, &small, 16).0.is_empty());
    let sbar_drawn = |play: &mut Play, hud: &Hud| {
        let sbar = play.pics.get("sbar").unwrap().0;
        layer(play, hud)
            .iter()
            .any(|(draw, _)| draw.pic == Some(sbar))
    };
    assert!(sbar_drawn(&mut play, &small));
    small.view_size = ViewSize::Intermission(100.0);
    assert!(!sbar_drawn(&mut play, &small));
    play.look = Look::GlQuake;
    assert!(
        sbar_drawn(&mut play, &small),
        "GLQuake's look draws what the client gives it"
    );
}

// spec VIEW-6.6: GLQuake's `R_SetupGL` scales the view rectangle to the window and widens each
// side not at its edge by a pixel, but the bottom; QuakeSpasm's scales it alone
#[test]
fn the_view_rectangle_becomes_the_viewport() {
    let rect = |vrect, setup| ViewRect {
        vrect,
        screen: [640, 480],
        setup,
    };
    let viewport = [10.0, 20.0, 1280.0, 960.0];
    assert_eq!(
        rect([160, 96, 320, 240], ViewSetup::GlQuake).within(viewport),
        [329.0, 211.0, 642.0, 481.0]
    );
    assert_eq!(
        rect([0, 0, 640, 432], ViewSetup::GlQuake).within(viewport),
        [10.0, 20.0, 1280.0, 864.0]
    );
    assert_eq!(
        rect([160, 96, 320, 240], ViewSetup::QuakeSpasm).within(viewport),
        [330.0, 212.0, 640.0, 480.0]
    );
    assert_eq!(
        rect([0, 0, 640, 480], ViewSetup::QuakeSpasm).within(viewport),
        viewport
    );
}

// spec VIEW-6.6: a frame carries its view rectangle, drawn with the rectangle's aspect
#[test]
fn a_frame_is_drawn_in_its_view_rectangle() {
    let mut play = play();
    play.screen = [640, 480];
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let small = Hud {
        view_size: ViewSize::Playing(50.0),
        ..Hud::default()
    };
    let callback = play.frame(&Scene::default(), &small, &bsp, &mut mesh, 4.0 / 3.0);
    assert_eq!(
        callback.view.rect,
        Some(ViewRect {
            vrect: [160, 96, 320, 240],
            screen: [640, 480],
            setup: ViewSetup::GlQuake,
        })
    );
    let full = play.frame(
        &Scene::default(),
        &Hud::default(),
        &bsp,
        &mut mesh,
        4.0 / 3.0,
    );
    // 640 by 432 is wider than the 4:3 window, so the same field across shows less height;
    // the small view is 4:3, as the window is.
    assert_ne!(callback.view.clip_from_world, full.view.clip_from_world);
    let refdef = Scene::default().view;
    let window = Camera::clip_from_view(
        refdef.origin,
        refdef.angles,
        Look::GlQuake.fov_x(refdef.fov_x, 4.0 / 3.0, FovAdapt::Adapted),
        4.0 / 3.0,
    );
    assert_eq!(callback.view.clip_from_world, window);
}

// spec VIEW-7.4, VIEW-7.5, VIEW-7.6: the net 64 right of the view's corner, QuakeWorld's rate
// at the right above the bar, the pause centred above the bar, or on QuakeSpasm's menu canvas
// spec VIEW-7.7: the loading plaque where the pause is
#[test]
fn the_screens_pictures_are_placed_by_the_look() {
    let mut play = play();
    play.screen = [640, 480];
    let image = |side: u32| Image {
        width: side * 5,
        height: side,
        rgba: vec![7; usize::try_from(side * side * 5 * 4).unwrap()],
    };
    play.pics.add("gfx/pause.lmp", image(20));
    play.pics.add("gfx/loading.lmp", image(10));
    play.pics.add("net", image(4));
    play.pics.add("turtle", image(6));
    let screen = |pics: Vec<ScreenPic>| Hud {
        screen: pics,
        view_size: ViewSize::Playing(50.0),
        ..Hud::default()
    };
    let quads_of = |play: &mut Play, hud: &Hud, name: &str| {
        let index = play.pics.get(name).unwrap().0;
        layer(play, hud)
            .into_iter()
            .filter(|(draw, _)| draw.pic == Some(index))
            .flat_map(|(_, quads)| quads)
            .collect::<Vec<_>>()
    };
    // The view at 50 is [160, 96, 320, 240] (VIEW-6.4).
    let hud = screen(vec![ScreenPic::Net, ScreenPic::Turtle, ScreenPic::Pause]);
    assert_eq!(
        quads_of(&mut play, &hud, "net"),
        [([224.0, 96.0], [20.0, 4.0])]
    );
    assert_eq!(
        quads_of(&mut play, &hud, "turtle"),
        [([160.0, 96.0], [30.0, 6.0])]
    );
    assert_eq!(
        quads_of(&mut play, &hud, "gfx/pause.lmp"),
        [([270.0, 206.0], [100.0, 20.0])]
    );
    let conchars = play.pics.get("conchars").unwrap().0;
    let fps = layer(&mut play, &screen(vec![ScreenPic::Fps(7)]));
    let chars: Vec<_> = fps
        .into_iter()
        .filter(|(draw, _)| draw.pic == Some(conchars))
        .flat_map(|(_, quads)| quads)
        .collect();
    // "  7 FPS": the spaces are not drawn; x = 640 - 7 * 8 - 8, y = 480 - 48 - 8.
    assert_eq!(chars.len(), 4);
    assert_eq!(chars[0].0, [592.0, 424.0]);
    let loading = screen(vec![ScreenPic::Loading]);
    assert_eq!(
        quads_of(&mut play, &loading, "gfx/loading.lmp"),
        [([295.0, 211.0], [50.0, 10.0])]
    );
    assert!(quads_of(&mut play, &loading, "gfx/pause.lmp").is_empty());
    play.look = Look::QuakeSpasm;
    play.screen = [1280, 800];
    assert_eq!(
        quads_of(&mut play, &hud, "gfx/pause.lmp"),
        [([590.0, 386.0], [100.0, 20.0])]
    );
}

/// `play` in QuakeSpasm's look on `screen`, with `canvases`.
fn quakespasm(screen: [i32; 2], canvases: Canvases) -> Play {
    let mut play = play();
    play.look = Look::QuakeSpasm;
    play.screen = screen;
    play.canvases = canvases;
    play
}

fn sbar_item() -> HudItem {
    HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    }
}

// spec REND-13.10: the bar's canvas takes CLAMP (1, scr_sbarscale, glwidth / 320) at the bottom
// centre, or across the screen in deathmatch; the menus' CLAMP (1, scr_menuscale, the fit),
// centred both ways; a viewport's size truncated as glViewport takes it
#[test]
fn quakespasms_canvases_take_their_scales() {
    let doubled = Canvases {
        bar_scale: 2.0,
        menu_scale: 2.0,
        ..Canvases::default()
    };
    let mut play = quakespasm([1280, 800], doubled);
    let bar = layer(&mut play, &hud(Anchor::Bar, vec![sbar_item()]));
    assert_eq!(bar[0].1, [([320.0, 752.0], [640.0, 48.0])]);
    let deathmatch = Hud {
        bar_layout: BarLayout::Across,
        ..hud(Anchor::Bar, vec![sbar_item()])
    };
    assert_eq!(
        layer(&mut play, &deathmatch)[0].1,
        [([0.0, 752.0], [640.0, 48.0])]
    );
    let menu = layer(&mut play, &hud(Anchor::Centered, vec![sbar_item()]));
    assert_eq!(menu[0].1, [([320.0, 200.0], [640.0, 48.0])]);
    // The menu's scale stops where the canvas fills the screen, 4 here.
    play.canvases.menu_scale = 10.0;
    let menu = layer(&mut play, &hud(Anchor::Centered, vec![sbar_item()]));
    assert_eq!(menu[0].1, [([0.0, 0.0], [1280.0, 96.0])]);
    // On a screen narrower than the bar CLAMP's maximum wins: the bar shrinks to 300 / 320.
    let mut narrow = quakespasm([300, 200], Canvases::default());
    let bar = layer(&mut narrow, &hud(Anchor::Bar, vec![sbar_item()]));
    assert_eq!(bar[0].1, [([0.0, 177.5], [300.0, 22.5])]);
    // A menu canvas on an odd height: "`gly + (glheight - 200*s) / 2`" from the bottom.
    let mut odd = quakespasm([640, 481], Canvases::default());
    let menu = layer(&mut odd, &hud(Anchor::Centered, vec![sbar_item()]));
    assert_eq!(menu[0].1, [([160.0, 141.0], [320.0, 24.0])]);
}

// spec REND-13.10: QuakeSpasm's crosshair is '+' at (-4, -4) of a canvas whose 0,0 is the
// view's centre, at CLAMP (1, scr_crosshairscale, 10)
#[test]
fn quakespasms_crosshair_takes_its_scale() {
    let conchars = |play: &mut Play, screen: [i32; 2]| {
        play.screen = screen;
        let hud = Hud {
            crosshair: Some((
                CrosshairSettings {
                    crosshair: 1.0,
                    offset: [0.0; 2],
                    color: 0.0,
                },
                Dialect::Quake,
            )),
            view_size: ViewSize::Playing(100.0),
            ..Hud::default()
        };
        let index = play.pics.get("conchars").unwrap().0;
        layer(play, &hud)
            .into_iter()
            .filter(|(draw, _)| draw.pic == Some(index))
            .flat_map(|(_, quads)| quads)
            .collect::<Vec<_>>()
    };
    let mut play = quakespasm([640, 480], Canvases::default());
    assert_eq!(
        conchars(&mut play, [640, 480]),
        [([316.0, 236.0], [8.0, 8.0])]
    );
    // An odd height's spare row is above the viewport, so the centre is a row lower.
    assert_eq!(
        conchars(&mut play, [640, 481]),
        [([316.0, 237.0], [8.0, 8.0])]
    );
    play.canvases.crosshair_scale = 2.0;
    assert_eq!(
        conchars(&mut play, [640, 480]),
        [([312.0, 232.0], [16.0, 16.0])]
    );
    play.canvases.crosshair_scale = 20.0;
    assert_eq!(
        conchars(&mut play, [640, 480]),
        [([280.0, 200.0], [80.0, 80.0])]
    );
    play.canvases.crosshair_scale = 0.5;
    assert_eq!(
        conchars(&mut play, [640, 480]),
        [([316.0, 236.0], [8.0, 8.0])]
    );
}

// spec REND-13.10: the bar's backgrounds are Sbar_DrawPicAlpha in QuakeSpasm's look, blended at
// scr_sbaralpha; GLQuake's and any other picture are drawn opaque, alpha tested
#[test]
fn quakespasm_blends_the_bars_backgrounds() {
    let back = HudItem::BarBack {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    };
    let mut play = quakespasm([640, 480], Canvases::default());
    let drawn = layer(&mut play, &hud(Anchor::Bar, vec![back.clone()]));
    assert_eq!(drawn[0].0.blend, FlatBlend::Blended);
    let callback_alpha = |play: &mut Play, item: HudItem| {
        let lighting = samples(&[50]);
        let bsp = bsp(&MapSpec::default(), &lighting);
        let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
        let callback = play.frame(
            &Scene::default(),
            &hud(Anchor::Bar, vec![item]),
            &bsp,
            &mut mesh,
            1.0,
        );
        callback.flat.vertices[0].color[3]
    };
    assert_eq!(callback_alpha(&mut play, back.clone()), 0.75);
    play.canvases.bar_alpha = 0.25;
    assert_eq!(callback_alpha(&mut play, back.clone()), 0.25);
    assert_eq!(callback_alpha(&mut play, sbar_item()), 1.0);
    let opaque = layer(&mut play, &hud(Anchor::Bar, vec![sbar_item()]));
    assert_eq!(opaque[0].0.blend, FlatBlend::AlphaTest);
    play.look = Look::GlQuake;
    let glquake = layer(&mut play, &hud(Anchor::Bar, vec![back.clone()]));
    assert_eq!(glquake[0].0.blend, FlatBlend::AlphaTest);
    assert_eq!(callback_alpha(&mut play, back), 1.0);
}

// spec REND-13.10: with scr_sbaralpha 1 QuakeSpasm leaves sb_lines for the bar, at its scale,
// and Sbar_Draw tiles beside a bar narrower than the screen, beside its right in deathmatch
#[test]
fn quakespasm_tiles_beside_an_opaque_bar() {
    let opaque = Canvases {
        bar_alpha: 1.0,
        ..Canvases::default()
    };
    let mut play = quakespasm([640, 480], opaque);
    let mut bar = hud(Anchor::Bar, vec![sbar_item()]);
    bar.view_size = ViewSize::Playing(100.0);
    let (covered, _) = backtiled(&mut play, &bar, 16);
    // 48 rows under a view of 640 by 432, a bar 320 wide in the middle.
    assert!(!covered.is_empty());
    assert!(
        covered
            .iter()
            .all(|&[x, y]| y >= 432 && !(160..480).contains(&x))
    );
    assert_eq!(covered.len(), 20 * 3);
    let deathmatch = Hud {
        bar_layout: BarLayout::Across,
        ..bar.clone()
    };
    let (covered, _) = backtiled(&mut play, &deathmatch, 16);
    assert!(covered.iter().all(|&[x, y]| y >= 432 && x >= 320));
    assert_eq!(covered.len(), 20 * 3);
    play.canvases.bar_scale = 2.0;
    // Twice as tall and as wide: nothing beside a bar the screen's width.
    assert_eq!(play.view_rect(&bar), [0, 0, 640, 384]);
    assert!(backtiled(&mut play, &bar, 16).0.is_empty());
    bar.view_size = ViewSize::Playing(110.0);
    assert_eq!(play.view_rect(&bar), [0, 0, 640, 432]);
    play.canvases.bar_alpha = 0.99;
    assert_eq!(play.view_rect(&bar), [0, 0, 640, 480]);
}

// spec VIEW-7.8: QuakeSpasm's rate and clock on the bottom right canvas at the console's
// scale, the rate a line up from a clock
#[test]
fn quakespasms_rate_and_clock_sit_in_the_corner() {
    let chars = |play: &mut Play, pics: Vec<ScreenPic>| {
        let index = play.pics.get("conchars").unwrap().0;
        let hud = Hud {
            screen: pics,
            ..Hud::default()
        };
        layer(play, &hud)
            .into_iter()
            .filter(|(draw, _)| draw.pic == Some(index))
            .flat_map(|(_, quads)| quads)
            .collect::<Vec<_>>()
    };
    let mut play = quakespasm([640, 480], Canvases::default());
    // "  60 fps": five characters drawn, the first two columns after 320 - 8 * 8, on a canvas
    // at 640 - 320, 280 down.
    let rate = chars(&mut play, vec![ScreenPic::FrameRate(59.6, Row::Bottom)]);
    assert_eq!(rate.len(), 5);
    assert_eq!(rate[0], ([592.0, 472.0], [8.0, 8.0]));
    let raised = chars(&mut play, vec![ScreenPic::FrameRate(60.0, Row::AboveClock)]);
    assert_eq!(raised[0], ([592.0, 464.0], [8.0, 8.0]));
    // "2:05" from 320 - 4 * 8.
    let clock = chars(&mut play, vec![ScreenPic::Clock(2, 5)]);
    assert_eq!(clock.len(), 4);
    assert_eq!(clock[0], ([608.0, 472.0], [8.0, 8.0]));
    // At scr_conscale 2 the canvas is twice the size.
    play.canvases.con_scale = 2.0;
    let clock = chars(&mut play, vec![ScreenPic::Clock(2, 5)]);
    assert_eq!(clock[0], ([576.0, 464.0], [16.0, 16.0]));
}

// spec VIEW-7.9: QuakeSpasm's counts on the bottom left canvas at the console's scale: a half
// dark box of 19 by 9 characters from line 16, then the heading, the rule and each count and
// its peak
#[test]
fn quakespasms_counts_sit_at_the_bottom_left() {
    let stats = DevStats::default();
    let mut play = quakespasm([640, 480], Canvases::default());
    let hud = Hud {
        screen: vec![ScreenPic::DevStats(stats)],
        ..Hud::default()
    };
    let conchars = play.pics.get("conchars").unwrap().0;
    let drawn = layer(&mut play, &hud);
    let fill: Vec<_> = drawn
        .iter()
        .filter(|(draw, _)| draw.pic.is_none() && draw.blend == FlatBlend::Blended)
        .flat_map(|(_, quads)| quads.clone())
        .collect();
    // The canvas is 320 by 200 at the bottom left, 280 down.
    assert_eq!(fill, [([0.0, 408.0], [152.0, 72.0])]);
    let chars: Vec<_> = drawn
        .iter()
        .filter(|(draw, _)| draw.pic == Some(conchars))
        .flat_map(|(_, quads)| quads.clone())
        .collect();
    // "devstats |Curr Peak" from (0, 128), "---------+---------" from (0, 136); each count's
    // line "Edicts   |   0    0" has its label, the bar and two zeros.
    assert_eq!(chars[0], ([0.0, 408.0], [8.0, 8.0]));
    // Each count's line draws its label's letters, the bar and two zeros.
    let labels = 6 + 6 + 9 + 6 + 7 + 5 + 8;
    assert_eq!(chars.len(), 17 + 19 + labels + 3 * 7);
    let rule = chars
        .iter()
        .filter(|(at, _)| at[1].to_bits() == 416.0_f32.to_bits())
        .count();
    assert_eq!(rule, 19);
    let last = chars
        .iter()
        .filter(|(at, _)| at[1].to_bits() == 472.0_f32.to_bits())
        .count();
    assert_eq!(last, 8 + 1 + 2, "Tempents|, then 0 and 0");
}

// spec REND-13.10: QuakeSpasm's console is laid out on vid.conwidth by vid.conheight and
// stretched over the screen; a menu or bar item among the console's keeps its own canvas
#[test]
fn quakespasms_console_is_stretched_from_its_width() {
    let index = |play: &Play| play.pics.get("conchars").unwrap().0;
    let console = |play: &mut Play, anchor| {
        let hud = Hud {
            console: vec![Placed {
                anchor,
                item: HudItem::Char {
                    x: 8,
                    y: 8,
                    ch: b'A',
                },
            }],
            ..Hud::default()
        };
        let conchars = index(play);
        layer(play, &hud)
            .into_iter()
            .filter(|(draw, _)| draw.pic == Some(conchars))
            .flat_map(|(_, quads)| quads)
            .collect::<Vec<_>>()
    };
    let mut play = quakespasm([1280, 800], Canvases::default());
    assert_eq!(
        console(&mut play, Anchor::Screen),
        [([8.0, 8.0], [8.0, 8.0])]
    );
    play.canvases.con_scale = 2.0;
    assert_eq!(
        console(&mut play, Anchor::Screen),
        [([16.0, 16.0], [16.0, 16.0])]
    );
    assert_eq!(
        console(&mut play, Anchor::Centered),
        [([488.0, 308.0], [8.0, 8.0])]
    );
    play.look = Look::GlQuake;
    assert_eq!(
        console(&mut play, Anchor::Screen),
        [([8.0, 8.0], [8.0, 8.0])]
    );
}

// spec QW-16.1: QuakeWorld's heads-up bar leaves the view the whole screen and its solid bar
// keeps its 48 rows at a view size of 100 in either look, tiled only where the bar's `Draw_TileClear` asks, not by
// Quake's bar tile; spec QW-16.3: a sub-picture is the part of its picture it names;
// spec QW-16.6: the ranking is drawn around x 160
#[test]
fn quakeworlds_bar_places_its_own_pieces() {
    let mut play = play();
    play.screen = [640, 480];
    for look in [Look::GlQuake, Look::QuakeSpasm] {
        play.look = look;
        let sbar = HudItem::Pic {
            name: "sbar".to_owned(),
            x: 0,
            y: 456,
        };
        let heads_up = Hud {
            bar_layout: BarLayout::QuakeWorld(Sbar::HeadsUp),
            ..hud(Anchor::Screen, vec![sbar.clone()])
        };
        assert_eq!(play.view_rect(&heads_up), [0, 0, 640, 480], "{look:?}");
        assert!(backtiled(&mut play, &heads_up, 16).0.is_empty(), "{look:?}");
        let solid = Hud {
            bar_layout: BarLayout::QuakeWorld(Sbar::Solid),
            ..heads_up.clone()
        };
        assert_eq!(play.view_rect(&solid), [0, 0, 640, 432], "{look:?}");
        assert!(backtiled(&mut play, &solid, 16).0.is_empty(), "{look:?}");
        let tiled = Hud {
            bar: [
                sbar,
                HudItem::TileClear {
                    x: 320,
                    y: 432,
                    w: 320,
                    h: 48,
                },
            ]
            .into_iter()
            .map(|item| Placed {
                anchor: Anchor::Screen,
                item,
            })
            .collect(),
            ..solid.clone()
        };
        let (covered, _) = backtiled(&mut play, &tiled, 16);
        assert_eq!(covered.len(), 20 * 3, "{look:?}");
        assert!(covered.iter().all(|&[x, y]| x >= 320 && y >= 432));
    }
    play.look = Look::GlQuake;
    let part = HudItem::SubPic {
        name: "sbar".to_owned(),
        x: 598,
        y: 380,
        src: [3, 0, 42, 11],
    };
    let around = HudItem::Lmp {
        path: "gfx/ranking.lmp".to_owned(),
        x: LmpX::Around(160),
        y: 0,
    };
    let quake_world = |items| Hud {
        bar_layout: BarLayout::QuakeWorld(Sbar::HeadsUp),
        ..hud(Anchor::Screen, items)
    };
    let out = layer(&mut play, &quake_world(vec![part, around]));
    assert_eq!(out[0].1, [([598.0, 380.0], [42.0, 11.0])]);
    assert_eq!(out[1].1, [([110.0, 0.0], [100.0, 20.0])]);
    let callback = {
        let lighting = samples(&[50]);
        let bsp = bsp(&MapSpec::default(), &lighting);
        let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
        let part = HudItem::SubPic {
            name: "sbar".to_owned(),
            x: 0,
            y: 0,
            src: [32, 6, 64, 12],
        };
        play.frame(
            &Scene::default(),
            &quake_world(vec![part]),
            &bsp,
            &mut mesh,
            1.0,
        )
        .flat
    };
    let corners: Vec<[f32; 2]> = callback.vertices.iter().map(|v| v.texture).collect();
    assert!(corners.contains(&[0.1, 0.25]), "{corners:?}");
    assert!(corners.contains(&[0.3, 0.75]), "{corners:?}");
}

// spec QW-17.2: the net graph's texels become the frame's texture, 255 keeping its colour
// with no alpha, drawn at 256 by 32 with the netgraph picture
// spec QW-17.1: the graph is drawn before the bar
#[test]
fn the_net_graph_is_its_own_texture() {
    let mut play = play();
    play.screen = [640, 480];
    let net_graph = play.pics.get("netgraph").unwrap().0;
    assert_eq!(play.assets().net_graph, Some(net_graph));
    let mut texels = vec![255_u8; 256 * 32];
    texels[0] = 0xfe;
    let graph = Hud {
        net_graph: vec![Placed {
            anchor: Anchor::Screen,
            item: HudItem::NetGraph {
                x: 8,
                y: 391,
                texels: texels.clone(),
            },
        }],
        bar_layout: BarLayout::QuakeWorld(Sbar::HeadsUp),
        ..hud(
            Anchor::Screen,
            vec![HudItem::Pic {
                name: "sbar".to_owned(),
                x: 0,
                y: 456,
            }],
        )
    };
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let flat = play
        .frame(&Scene::default(), &graph, &bsp, &mut mesh, 1.0)
        .flat;
    let image = flat.net_graph.unwrap();
    assert_eq!((image.width, image.height), (256, 32));
    let [r, g, b, _] = palette().rgba(0xfe);
    assert_eq!(image.rgba[..4], [r, g, b, 255]);
    let [r, g, b, _] = palette().rgba(0xff);
    assert_eq!(image.rgba[4..8], [r, g, b, 0]);
    let draws: Vec<_> = layer(&mut play, &graph)
        .into_iter()
        .map(|(draw, quads)| (draw.pic, quads))
        .collect();
    assert_eq!(
        draws[0],
        (Some(net_graph), vec![([8.0, 391.0], [256.0, 32.0])])
    );
    let sbar = play.pics.get("sbar").unwrap().0;
    assert_eq!(draws[1].0, Some(sbar));
    // A frame with no graph writes no texels.
    let none = play
        .frame(&Scene::default(), &Hud::default(), &bsp, &mut mesh, 1.0)
        .flat;
    assert_eq!(none.net_graph, None);
}

// spec H2-22.10: a Hexen II entity's skin from 100 to 255 is gfx/skin%d.lmp, read as a
// picture whose 255 is clear in a neighbour's colour; a number with no picture, one past 255
// or Quake's models keep the model's skin
#[test]
fn hexen2_skins_from_100_are_pictures() {
    let bytes = mdl(&MdlSpec::default());
    let pic = |w: i32, h: i32, pixels: &[u8]| {
        let mut lmp = w.to_le_bytes().to_vec();
        lmp.extend(h.to_le_bytes());
        lmp.extend(pixels);
        lmp
    };
    let stone = pic(2, 1, &[40, 255]);
    let empty = pic(0, 0, &[]);
    let read = |name: &str| match name {
        "progs/statue.mdl" => Some(bytes.clone()),
        "gfx/skin100.lmp" => Some(stone.clone()),
        "gfx/skin101.lmp" => Some(empty.clone()),
        _ => None,
    };
    let names = [String::new(), "progs/statue.mdl".to_owned()];
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let scene = |skin| Scene {
        entities: vec![SceneEntity {
            entity: EntitySlot::new(5),
            model: ModelIndex::new(1),
            skin,
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let mut hexen2 = play();
    hexen2.model_game = crate::ModelGame::Hexen2;
    hexen2.load_models(&names, &read, &|_| Some(0)).unwrap();
    let model_skins = hexen2.skins.len() - 1;
    assert_eq!(model_skins, 1);
    let image = &hexen2.skins[model_skins];
    assert_eq!((image.width, image.height), (2, 1));
    let colour = palette().rgba(40);
    assert_eq!(
        image.rgba,
        [colour, [colour[0], colour[1], colour[2], 0]].concat()
    );
    let mut drawn = |play: &mut Play, skin| {
        let frame = play.frame(&scene(skin), &Hud::default(), &bsp, &mut mesh, 1.0);
        frame.models.draws[0].skin
    };
    assert_eq!(drawn(&mut hexen2, 100), 1);
    for kept in [0, 99, 101, 102, 256] {
        assert_eq!(drawn(&mut hexen2, kept), 0, "{kept}");
    }
    let mut quake = play();
    quake.load_models(&names, &read, &|_| Some(0)).unwrap();
    assert_eq!(quake.skins.len(), 1);
    assert_eq!(drawn(&mut quake, 100), 0);
}

// spec H2-22.11: a Hexen II alias entity of a glowing model adds its glow to each eye's
// frame, as its setting says; Quake's models have none
#[test]
fn hexen2_glows_reach_the_frame() {
    let bytes = mdl(&MdlSpec::default());
    let read = |name: &str| name.ends_with(".mdl").then(|| bytes.clone());
    let names = [String::new(), "models/fireball.mdl".to_owned()];
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let scene = Scene {
        entities: vec![SceneEntity {
            entity: EntitySlot::new(5),
            model: ModelIndex::new(1),
            origin: Vec3::new(512.0, 0.0, 0.0),
            ..SceneEntity::default()
        }],
        ..Scene::default()
    };
    let mut hexen2 = play();
    hexen2.model_game = crate::ModelGame::Hexen2;
    hexen2.load_models(&names, &read, &|_| Some(0)).unwrap();
    let frame = hexen2.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert_eq!(frame.sprites.glows.len(), 16 * 3);
    hexen2.glows.missiles = crate::GlowSetting::Off;
    let off = hexen2.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(off.sprites.glows.is_empty());
    let mut quake = play();
    quake.load_models(&names, &read, &|_| Some(0)).unwrap();
    let frame = quake.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    assert!(frame.sprites.glows.is_empty());
}

// spec H2-23.10: Hexen II's console background, `gfx/menu/conback.lmp`, is the one the console
// draws, in place of Quake's
#[test]
fn hexen2_s_conback_takes_quake_s_place() {
    let mut pics = pics();
    let mut lmp = 2_i32.to_le_bytes().to_vec();
    lmp.extend(1_i32.to_le_bytes());
    lmp.extend([7_u8, 7]);
    pics.add_hexen2_conback(&lmp, &palette()).unwrap();
    let (_, image) = pics.get(CONBACK).unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    assert!(matches!(
        pics.add_hexen2_conback(b"", &palette()),
        Err(PlayError::Wad(_))
    ));
}

// spec REND-10.6: `fog` takes the colour alone, the density and the colour, and either with a
// fade's time; each channel is kept within 0 to 1
#[test]
fn the_fog_command_takes_each_of_its_forms() {
    let mut state = FogState::new(Fog::default());
    assert_eq!(state.command(&[0.2, 1.5, -0.5], 0.0), None);
    assert_eq!(
        state.at(0.0).color,
        [0.2, 1.0, 0.0].map(|c: f32| (c * 255.0).round() / 255.0)
    );
    assert_eq!(
        state.at(0.0).density,
        0.0,
        "the colour alone keeps the density"
    );
    assert_eq!(state.command(&[0.1, 0.0, 0.0, 1.0], 0.0), None);
    assert_eq!(
        state.at(0.0),
        Fog {
            color: [0.0, 0.0, 1.0],
            density: 0.1
        }
    );
    // The density and a time fade from where the fog is to the new density over the time.
    assert_eq!(state.command(&[0.3, 2.0], 10.0), None);
    assert!((state.at(11.0).density - 0.2).abs() < 1e-6);
    assert_eq!(state.at(12.0).density, 0.3);
    assert_eq!(state.command(&[0.0, 1.0, 1.0, 1.0, 4.0], 20.0), None);
    let halfway = state.at(22.0);
    assert!((halfway.density - 0.15).abs() < 1e-6);
    assert_eq!(
        halfway.color,
        [0.5, 0.5, 1.0].map(|c: f32| (c * 255.0).round() / 255.0)
    );
}

// spec REND-10.6: `fog` with no words, or more than five, prints its usage and the values last
// set, and changes nothing
#[test]
fn the_fog_command_with_no_words_prints_its_usage() {
    let mut state = FogState::new(Fog {
        color: [0.5, 0.25, 1.0],
        density: 0.05,
    });
    let usage = "usage:\n   fog <density>\n   fog <red> <green> <blue>\n   \
                 fog <density> <red> <green> <blue>\ncurrent values:\n   \
                 \"density\" is \"0.050000\"\n   \"red\" is \"0.500000\"\n   \
                 \"green\" is \"0.250000\"\n   \"blue\" is \"1.000000\"\n";
    assert_eq!(state.command(&[], 0.0).as_deref(), Some(usage));
    assert_eq!(state.command(&[0.0; 6], 0.0).as_deref(), Some(usage));
    assert_eq!(state.at(0.0).density, 0.05);
}

/// A file of `docs/spec/vectors/fte-server/models/`.
fn vector(name: &str) -> Option<Vec<u8>> {
    let folder = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/spec/vectors/fte-server/models");
    std::fs::read(folder.join(name)).ok()
}

// spec FTEMDL-16.2: under FTE a model that is missing or does not read shows nothing, and under
// id's engine it stops the game
// spec FTEMDL-16.3: an IQM and a Half-Life model are drawn with the other models
#[test]
fn models_of_ftes_formats_are_drawn() {
    let names = [
        "",
        "solid.iqm",
        "life.mdl",
        "gone.mdl",
        "bad.iqm",
        "maps/b.bsp",
    ];
    let names = names.map(str::to_owned);
    let read = |name: &str| match name {
        "bad.iqm" => Some(b"nothing".to_vec()),
        name => vector(name),
    };
    let mut play = play();
    assert!(play.load_models(&names, &read, &|_| None).is_err());
    play.model_formats = ModelFormats::Fte;
    play.load_models(&names, &read, &|_| None).unwrap();
    let kinds = [Model::None, Model::None, Model::None, Model::External];
    assert_eq!(
        [
            &play.models[0],
            &play.models[3],
            &play.models[4],
            &play.models[5]
        ],
        kinds.each_ref()
    );
    let lighting = samples(&[50]);
    let bsp = bsp(&MapSpec::default(), &lighting);
    let mut mesh = MapMesh::build(&bsp, &palette(), Look::GlQuake).unwrap();
    let entity = |model| SceneEntity {
        entity: EntitySlot::new(5),
        model: ModelIndex::new(model),
        ..SceneEntity::default()
    };
    let scene = Scene {
        entities: (1..5).map(entity).collect(),
        view: Refdef {
            weapon: Weapon {
                model: ModelIndex::new(1),
                ..Weapon::default()
            },
            ..Refdef::default()
        },
        ..Scene::default()
    };
    let callback = play.frame(&scene, &Hud::default(), &bsp, &mut mesh, 1.0);
    let draws = &callback.models.draws;
    assert!(draws.len() >= 2, "{draws:?}");
    let vertices: u32 = draws.iter().map(|draw| draw.count).sum();
    assert_eq!(
        usize::try_from(vertices).unwrap(),
        callback.models.vertices.len()
    );
    // Each has its own pictures, and they follow each other in the vertices.
    assert!(
        draws
            .windows(2)
            .all(|two| two[1].first == two[0].first + two[0].count)
    );
    let last = draws.last().unwrap();
    assert!(last.skin > draws[0].skin && last.skin < play.skins.len());
    assert!(!callback.weapon.draws.is_empty());
}
