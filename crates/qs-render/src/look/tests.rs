// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::float_cmp_const,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: exact inputs give exact floats; a failed unwrap or index is a failed test"
)]

use std::sync::OnceLock;

use qc_progs::{Game, GameProfile};
use qs_bsp::{MipLevels, Texture};
use qs_bytes::crc::crc_block;
use qs_client::{BarLayout, ConsoleHold, Layout, ViewSize};

use super::{Canvases, FovAdapt, Look};
use crate::mesh::GAMMA;

// spec REND-13.1: QuakeSpasm's look is the default
#[test]
fn quakespasm_is_the_default_look() {
    assert_eq!(Look::default(), Look::QuakeSpasm);
}

// spec REND-13.2: QuakeSpasm's gamma leaves the palette as it is; GLQuake's is 0.7
#[test]
fn each_look_has_its_gamma() {
    assert_eq!(Look::QuakeSpasm.gamma(), 1.0);
    assert_eq!(Look::GlQuake.gamma(), GAMMA);
}

// spec REND-13.19: overbright shifts by 8 and doubles the light; GLQuake shifts by 7
// spec REND-13.24, REND-13.16: QuakeSpasm filters between mip levels and lights fullbrights
#[test]
fn each_look_ships_its_surfaces() {
    use crate::surfaces::{Fullbrights, Overbright, Surfaces, TextureMode};
    let quakespasm = Look::QuakeSpasm.surfaces();
    assert_eq!(quakespasm, Surfaces::default());
    assert_eq!(
        (
            quakespasm.fullbrights,
            quakespasm.overbright,
            quakespasm.mode
        ),
        (
            Fullbrights::Glow,
            Overbright::Doubled,
            TextureMode::LinearMipmapLinear
        )
    );
    assert_eq!(
        (
            quakespasm.overbright.light_shift(),
            quakespasm.overbright.light_scale()
        ),
        (8, 2.0)
    );
    let glquake = Look::GlQuake.surfaces();
    assert_eq!(
        (glquake.fullbrights, glquake.overbright, glquake.mode),
        (
            Fullbrights::Lit,
            Overbright::Plain,
            TextureMode::LinearMipmapNearest
        )
    );
    assert_eq!(
        (
            glquake.overbright.light_shift(),
            glquake.overbright.light_scale()
        ),
        (7, 1.0)
    );
}

// spec REND-13.6: AdaptFovx keeps a 4:3 image's height: 90 across at 4:3, about 100.39 at
// 16:10 and 106.26 at 16:9; GLQuake keeps 90; an aspect that is not positive keeps it too
#[test]
fn the_view_widens_with_the_image() {
    assert_eq!(
        Look::QuakeSpasm.fov_x(90.0, 4.0 / 3.0, FovAdapt::Adapted),
        90.0
    );
    let wide = Look::QuakeSpasm.fov_x(90.0, 1.6, FovAdapt::Adapted);
    assert!((wide - 100.388_6).abs() < 1e-3, "{wide}");
    let wider = Look::QuakeSpasm.fov_x(90.0, 16.0 / 9.0, FovAdapt::Adapted);
    assert!((wider - 106.260_2).abs() < 1e-3, "{wider}");
    assert!(
        Look::QuakeSpasm.fov_x(90.0, 0.75, FovAdapt::Adapted) < 90.0,
        "a tall image narrows"
    );
    assert_eq!(Look::GlQuake.fov_x(90.0, 1.6, FovAdapt::Adapted), 90.0);
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, 0.0, FovAdapt::Adapted), 90.0);
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, -1.0, FovAdapt::Adapted), 90.0);
}

// spec VIEW-6.4: GLQuake's view rectangle leaves the bar's lines below a full view, centres a
// smaller one above them, widens one under 96 to 96 and takes an intermission as 120
#[test]
fn glquakes_view_leaves_room_for_the_bar() {
    let rect = |size| {
        Look::GlQuake.view_rect([640, 480], (size, BarLayout::Centred), &Canvases::default())
    };
    assert_eq!(rect(ViewSize::Playing(120.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(110.0)), [0, 0, 640, 456]);
    assert_eq!(rect(ViewSize::Playing(100.0)), [0, 0, 640, 432]);
    assert_eq!(rect(ViewSize::Playing(50.0)), [160, 96, 320, 240]);
    assert_eq!(rect(ViewSize::Intermission(50.0)), [0, 0, 640, 480]);
    assert_eq!(
        Look::GlQuake.view_rect(
            [200, 150],
            (ViewSize::Playing(30.0), BarLayout::Centred),
            &Canvases::default()
        ),
        [52, 0, 96, 102]
    );
}

// spec VIEW-6.4: QuakeSpasm's view rectangle leaves no bar and is centred on the screen, in an
// intermission too, and is at least 96 wide
#[test]
fn quakespasms_view_is_centred_on_the_screen() {
    let rect = |size| {
        Look::QuakeSpasm.view_rect([640, 480], (size, BarLayout::Centred), &Canvases::default())
    };
    assert_eq!(rect(ViewSize::Playing(120.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(100.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(50.0)), [160, 120, 320, 240]);
    assert_eq!(rect(ViewSize::Intermission(50.0)), [160, 120, 320, 240]);
    assert_eq!(
        Look::QuakeSpasm.view_rect(
            [200, 150],
            (ViewSize::Playing(30.0), BarLayout::Centred),
            &Canvases::default()
        ),
        [52, 52, 96, 45]
    );
}

// spec REND-13.10: QuakeSpasm's screen settings have its defaults and are read by name
#[test]
fn quakespasms_screen_settings_read_by_name() {
    let defaults = Canvases::default();
    assert_eq!(
        [
            defaults.menu_scale,
            defaults.bar_scale,
            defaults.bar_alpha,
            defaults.con_width,
            defaults.con_scale,
            defaults.crosshair_scale,
            defaults.con_alpha,
        ],
        [1.0, 1.0, 0.75, 0.0, 1.0, 1.0, 0.5]
    );
    assert_eq!(defaults.fov_adapt, FovAdapt::Adapted);
    let read = Canvases::read(|name| match name {
        "scr_menuscale" => 2.0,
        "scr_sbarscale" => 3.0,
        "scr_sbaralpha" => 0.5,
        "scr_conwidth" => 640.0,
        "scr_conscale" => 4.0,
        "scr_crosshairscale" => 5.0,
        "scr_conalpha" => 0.25,
        _ => 0.0,
    });
    assert_eq!(
        [
            read.menu_scale,
            read.bar_scale,
            read.bar_alpha,
            read.con_width,
            read.con_scale,
            read.crosshair_scale,
            read.con_alpha,
        ],
        [2.0, 3.0, 0.5, 640.0, 4.0, 5.0, 0.25]
    );
    assert_eq!(read.fov_adapt, FovAdapt::Kept);
    assert_eq!(
        Canvases::read(|name| if name == "fov_adapt" { 2.0 } else { 0.0 }).fov_adapt,
        FovAdapt::Adapted
    );
}

// spec REND-13.10: SCR_Conwidth_f's console width: scr_conwidth above 0, else the width over
// scr_conscale above 0, else the screen's; held to 320 and the screen, rounded down to 8; the
// height keeps the screen's shape
#[test]
fn quakespasms_console_width_follows_its_settings() {
    let console = |con_width, con_scale, screen| {
        Canvases {
            con_width,
            con_scale,
            ..Canvases::default()
        }
        .console(screen)
    };
    assert_eq!(console(0.0, 1.0, [1280, 800]), [1280, 800]);
    assert_eq!(console(0.0, 2.0, [1280, 800]), [640, 400]);
    assert_eq!(console(0.0, 3.0, [1280, 800]), [424, 265]);
    assert_eq!(console(0.0, 10.0, [1280, 800]), [320, 200]);
    assert_eq!(console(0.0, 0.5, [1280, 800]), [1280, 800]);
    assert_eq!(console(0.0, 0.0, [1280, 800]), [1280, 800]);
    assert_eq!(console(0.0, -1.0, [1280, 800]), [1280, 800]);
    assert_eq!(console(700.0, 2.0, [1280, 800]), [696, 435]);
    assert_eq!(console(-5.0, 2.0, [1280, 800]), [640, 400]);
    // A screen narrower than 320: the width, under CLAMP's minimum, takes it.
    assert_eq!(console(0.0, 1.0, [300, 200]), [320, 213]);
    assert_eq!(
        Look::GlQuake.console_size([640, 480], &Canvases::default()),
        [640, 480]
    );
    assert_eq!(
        Look::QuakeSpasm.console_size(
            [1280, 800],
            &Canvases {
                con_scale: 2.0,
                ..Canvases::default()
            }
        ),
        [640, 400]
    );
}

// spec REND-13.10: the canvases' scales, each CLAMP (minval, value, maxval), the maximum
// winning above it even below the minimum
#[test]
fn quakespasms_scales_are_clamped() {
    let canvases = |menu_scale, bar_scale, crosshair_scale| Canvases {
        menu_scale,
        bar_scale,
        crosshair_scale,
        ..Canvases::default()
    };
    assert_eq!(canvases(2.0, 2.0, 2.0).bar(1280), 2.0);
    assert_eq!(canvases(2.0, 9.0, 2.0).bar(1280), 4.0);
    assert_eq!(canvases(2.0, 0.5, 2.0).bar(1280), 1.0);
    assert_eq!(canvases(2.0, 1.0, 2.0).bar(160), 0.5);
    assert_eq!(canvases(2.0, 0.5, 2.0).bar(160), 1.0);
    assert_eq!(canvases(2.0, 1.0, 1.0).menu([1280, 800]), 2.0);
    assert_eq!(canvases(9.0, 1.0, 1.0).menu([1280, 600]), 3.0);
    assert_eq!(canvases(0.0, 1.0, 1.0).menu([1280, 800]), 1.0);
    assert_eq!(canvases(1.0, 1.0, 1.0).menu([160, 800]), 0.5);
    assert_eq!(canvases(1.0, 1.0, 3.0).crosshair(), 3.0);
    assert_eq!(canvases(1.0, 1.0, 30.0).crosshair(), 10.0);
    assert_eq!(canvases(1.0, 1.0, 0.0).crosshair(), 1.0);
    assert_eq!(canvases(1.0, 1.0, 1.0).bar_width(1280), 320.0);
    assert_eq!(canvases(1.0, 2.5, 1.0).bar_width(1280), 800.0);
    assert_eq!(canvases(1.0, 9.0, 1.0).bar_width(1280), 1280.0);
    // 320 is not under the minimum, so above the maximum it takes the screen's width.
    assert_eq!(canvases(1.0, 1.0, 1.0).bar_width(200), 200.0);
}

// spec REND-13.10: QuakeSpasm's sb_lines is 0 in an intermission, with scr_sbaralpha under 1
// or from viewsize 120, else 24 or 48 at the bar's scale; its view is centred above them
#[test]
fn quakespasms_bar_lines_follow_the_bars_alpha_and_scale() {
    let opaque = Canvases {
        bar_alpha: 1.0,
        ..Canvases::default()
    };
    let lines = |size, canvases: &Canvases| {
        Look::QuakeSpasm.bar_lines((size, BarLayout::Centred), 640, canvases)
    };
    assert_eq!(lines(ViewSize::Playing(100.0), &Canvases::default()), 0);
    assert_eq!(lines(ViewSize::Playing(100.0), &opaque), 48);
    assert_eq!(lines(ViewSize::Playing(110.0), &opaque), 24);
    assert_eq!(lines(ViewSize::Playing(120.0), &opaque), 0);
    assert_eq!(lines(ViewSize::Intermission(100.0), &opaque), 0);
    let doubled = Canvases {
        bar_scale: 2.0,
        ..opaque
    };
    assert_eq!(lines(ViewSize::Playing(100.0), &doubled), 96);
    let scaled = Canvases {
        bar_scale: 1.5,
        ..opaque
    };
    assert_eq!(lines(ViewSize::Playing(110.0), &scaled), 36);
    assert_eq!(
        Look::QuakeSpasm.view_rect(
            [640, 480],
            (ViewSize::Playing(50.0), BarLayout::Centred),
            &opaque
        ),
        [160, 96, 320, 240]
    );
    assert_eq!(
        Look::QuakeSpasm.view_rect(
            [640, 480],
            (ViewSize::Playing(100.0), BarLayout::Centred),
            &opaque
        ),
        [0, 0, 640, 432]
    );
    assert_eq!(
        Look::GlQuake.bar_lines(
            (ViewSize::Playing(100.0), BarLayout::Centred),
            640,
            &Canvases::default()
        ),
        48
    );
}

// spec H2-23.3: Hexen II's sb_lines is 36 below viewsize 110 and 0 from it or in an
// intermission; its view is the integer viewsize's share of the screen, at most all of it,
// all of it in an intermission, at least 96 wide, centred in the height above sb_lines
#[test]
fn hexen2s_view_leaves_36_lines_for_its_bar() {
    let canvases = Canvases::default();
    let lines = |size| Look::QuakeSpasm.bar_lines((size, BarLayout::Hexen2), 640, &canvases);
    assert_eq!(lines(ViewSize::Playing(109.9)), 36);
    assert_eq!(lines(ViewSize::Playing(110.0)), 0);
    assert_eq!(lines(ViewSize::Intermission(50.0)), 0);
    let rect = |size| Look::GlQuake.view_rect([640, 480], (size, BarLayout::Hexen2), &canvases);
    assert_eq!(rect(ViewSize::Playing(100.0)), [0, 0, 640, 444]);
    assert_eq!(rect(ViewSize::Playing(50.9)), [160, 102, 320, 240]);
    assert_eq!(rect(ViewSize::Playing(120.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Intermission(50.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(10.0)), [272, 186, 96, 72]);
}

// spec REND-13.6: with fov_adapt 0 QuakeSpasm keeps fov_x
#[test]
fn fov_adapt_zero_keeps_the_view() {
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, 1.6, FovAdapt::Kept), 90.0);
    assert_eq!(Look::GlQuake.fov_x(90.0, 1.6, FovAdapt::Adapted), 90.0);
}

// spec REND-13.10: QuakeSpasm's console background is scr_conalpha unless forced up
#[test]
fn quakespasms_console_alpha_is_its_setting() {
    let canvases = Canvases {
        con_alpha: 0.8,
        ..Canvases::default()
    };
    assert_eq!(
        Look::QuakeSpasm.console_alpha(400, 800, ConsoleHold::Sliding, &canvases),
        0.8
    );
    assert_eq!(
        Look::QuakeSpasm.console_alpha(400, 800, ConsoleHold::Forced, &canvases),
        1.0
    );
    assert_eq!(Look::QuakeSpasm.layout(), Layout::QuakeSpasm);
    assert_eq!(Look::GlQuake.layout(), Layout::GlQuake);
}

/// A 32 by 32 texture named `name` whose first row is 9 and the rest 3, with its last two
/// pixels chosen so its 1024 pixels' CRC is `b_shell1.bsp`'s, 65393.
fn shot1sid(name: &[u8]) -> (Texture<'static>, Vec<u8>) {
    static PIXELS: OnceLock<Vec<u8>> = OnceLock::new();
    let pixels = PIXELS
        .get_or_init(|| {
            let mut pixels: Vec<u8> = (0..1024).map(|i| if i < 32 { 9 } else { 3 }).collect();
            let tail = (0..=u16::MAX)
                .map(u16::to_le_bytes)
                .find(|tail| {
                    pixels[1022..].copy_from_slice(tail);
                    crc_block(&pixels) == 65393
                })
                .unwrap();
            pixels[1022..].copy_from_slice(&tail);
            pixels
        })
        .clone();
    let texture = Texture {
        name: name.to_vec(),
        width: 32,
        height: 32,
        offsets: [0; 4],
        pixels: Box::leak(pixels.clone().into_boxed_slice()),
        sky: false,
        palette: None,
        animation: None,
        shift: 0,
        levels: MipLevels::First,
    };
    (texture, pixels)
}

// spec REND-13.27: QuakeSpasm copies the bottom row over the top of b_shell1.bsp's 32 by 32
// `shot1sid` texture, known by its CRC; GLQuake's look and any other texture keep theirs
#[test]
fn the_shot1sid_texture_takes_its_bottom_row() {
    let (texture, pixels) = shot1sid(b"shot1sid");
    let fixed = Look::QuakeSpasm.texture_pixels(&texture);
    assert_eq!(fixed[..32], pixels[992..1024]);
    assert_eq!(fixed[32..], pixels[32..]);
    assert_eq!(*Look::GlQuake.texture_pixels(&texture), *pixels);
    let (other, pixels) = shot1sid(b"shot1side");
    assert_ne!(
        *Look::QuakeSpasm.texture_pixels(&other),
        *pixels,
        "the name is searched"
    );
    let (other, pixels) = shot1sid(b"shot2sid");
    assert_eq!(*Look::QuakeSpasm.texture_pixels(&other), *pixels);
    let (mut changed, mut pixels) = shot1sid(b"shot1sid");
    pixels[500] = 4;
    changed.pixels = Box::leak(pixels.clone().into_boxed_slice());
    assert_eq!(
        *Look::QuakeSpasm.texture_pixels(&changed),
        *pixels,
        "another CRC"
    );
    let (mut small, _) = shot1sid(b"shot1sid");
    small.width = 16;
    small.height = 16;
    assert_eq!(
        *Look::QuakeSpasm.texture_pixels(&small),
        pixels[..256],
        "another size"
    );
}

// spec H2-28.1: a Quake menu's black fade in uHexen2's look is GLQuake's 0.8; uHexen2 keeps every
// texture's pixels
#[test]
fn uhexen2s_look_falls_back_to_glquakes() {
    assert_eq!(Look::Hexen2.fade_alpha(), Look::GlQuake.fade_alpha());
    assert_ne!(Look::QuakeSpasm.fade_alpha(), Look::GlQuake.fade_alpha());
    let (texture, pixels) = shot1sid(b"shot1sid");
    assert_eq!(*Look::Hexen2.texture_pixels(&texture), *pixels);
}

// spec H2-28.3: uHexen2's gamma is 1 on the palette and corrects the whole frame; the blend is
// drawn as it is and there is no contrast
#[test]
fn uhexen2s_gamma_corrects_the_frame() {
    assert_eq!(Look::Hexen2.gamma(), 1.0);
    assert_eq!(Look::Hexen2.frame_gamma(0.7), 0.7);
    assert_eq!(Look::Hexen2.blend_gamma(0.7), 1.0);
    assert_eq!(Look::Hexen2.frame_contrast(1.5), 1.0);
}

// spec H2-28.2: uHexen2 ships GL_LINEAR_MIPMAP_NEAREST, no fullbright texels, lightmaps shifted
// by 7 and models not doubled
#[test]
fn uhexen2s_surfaces_are_bilinear_and_plain() {
    use crate::surfaces::{Fullbrights, Overbright, TextureMode};
    let surfaces = Look::Hexen2.surfaces();
    assert_eq!(
        (
            surfaces.fullbrights,
            surfaces.overbright,
            surfaces.models,
            surfaces.mode
        ),
        (
            Fullbrights::Lit,
            Overbright::Plain,
            Overbright::Plain,
            TextureMode::LinearMipmapNearest
        )
    );
    assert_eq!(surfaces.overbright.light_shift(), 7);
}

// spec H2-28.4: uHexen2's 2D layer is 640 wide, or the window's width when narrower, and as tall
// as the window's shape, or the window's own size when that is under 200 high; one layer, as
// GLQuake's, with the console as wide as it
#[test]
fn uhexen2s_layer_is_vid_conwidth() {
    let layer = |w: i32, h: i32| Look::Hexen2.layer([w, h], 1.0);
    assert_eq!(layer(1280, 720), [640, 360]);
    assert_eq!(layer(1920, 1200), [640, 400]);
    assert_eq!(layer(640, 480), [640, 480]);
    assert_eq!(layer(320, 240), [320, 240]);
    assert_eq!(layer(500, 400), [500, 400]);
    // 640 by 640 * 250 / 1000 = 160, under 200: the window's own size.
    assert_eq!(layer(1000, 250), [1000, 250]);
    assert_eq!(layer(1000, 313), [640, 200]);
    assert_eq!(layer(0, 0), [0, 0]);
    assert_eq!(Look::QuakeSpasm.layer([1280, 720], 16.0 / 9.0), [1280, 720]);
    assert_eq!(Look::GlQuake.layer([1280, 720], 16.0 / 9.0), [640, 360]);
    assert_eq!(Look::GlQuake.layer([0, 0], 0.01), [640, 6400]);
    assert_eq!(Look::Hexen2.layout(), Layout::GlQuake);
    assert_eq!(
        Look::Hexen2.console_size([640, 360], &Canvases::default()),
        [640, 360]
    );
    let canvases = Canvases::default();
    let rect = |look: Look| {
        look.view_rect(
            [640, 480],
            (ViewSize::Playing(50.0), BarLayout::Centred),
            &canvases,
        )
    };
    assert_eq!(rect(Look::Hexen2), rect(Look::GlQuake));
}

// spec H2-28.5: uHexen2's console background is opaque past three quarters of the screen and
// rises at 1.1 times its lines over that below, held to 1
#[test]
fn uhexen2s_console_rises_at_1_1() {
    let canvases = Canvases::default();
    let alpha = |lines| Look::Hexen2.console_alpha(lines, 480, ConsoleHold::Sliding, &canvases);
    assert_eq!(alpha(361), 1.0);
    assert_eq!(alpha(360), 1.0);
    assert_eq!(alpha(180), 1.1 * 180.0 / 360.0);
    assert_eq!(alpha(0), 0.0);
    assert_eq!(
        Look::GlQuake.console_alpha(180, 480, ConsoleHold::Sliding, &canvases),
        1.2 * 180.0 / 360.0
    );
    assert_eq!(
        Look::Hexen2.console_alpha(180, 480, ConsoleHold::Forced, &canvases),
        alpha(180)
    );
}

// spec H2-28.8: uHexen2's fov_adapt "1" widens the view as QuakeSpasm's AdaptFovx does
#[test]
fn uhexen2s_view_widens_with_the_image() {
    let adapted = Look::Hexen2.fov_x(90.0, 16.0 / 9.0, FovAdapt::Adapted);
    assert_eq!(
        adapted,
        Look::QuakeSpasm.fov_x(90.0, 16.0 / 9.0, FovAdapt::Adapted)
    );
    assert!(adapted > 106.0);
    assert_eq!(Look::Hexen2.fov_x(90.0, 16.0 / 9.0, FovAdapt::Kept), 90.0);
}

// spec H2-28.1: Hexen II is drawn in uHexen2's GL look without `--look`, Quake and QuakeWorld
// in QuakeSpasm's (REND-13.1)
#[test]
fn each_game_has_its_own_default_look() {
    for profile in GameProfile::all() {
        let look = match profile.game() {
            Game::Quake | Game::QuakeWorld => Look::QuakeSpasm,
            Game::Hexen2 => Look::Hexen2,
        };
        assert_eq!(Look::default_for(profile), look, "{profile:?}");
    }
}

// spec H2-28.5: only uHexen2's console background carries the engine's version
#[test]
fn only_hexen2s_console_carries_the_version() {
    assert_eq!(
        [Look::QuakeSpasm, Look::GlQuake, Look::Hexen2].map(Look::watermarks_console),
        [false, false, true]
    );
}
