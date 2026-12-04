// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::float_cmp_const,
    reason = "test code: exact inputs give exact floats"
)]

use qs_client::ViewSize;

use super::Look;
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

// spec REND-13.5: overbright shifts by 8 and doubles the light; GLQuake shifts by 7
#[test]
fn overbright_halves_the_lightmap_and_doubles_it_back() {
    assert_eq!(
        (
            Look::QuakeSpasm.light_shift(),
            Look::QuakeSpasm.light_scale()
        ),
        (8, 2.0)
    );
    assert_eq!(
        (Look::GlQuake.light_shift(), Look::GlQuake.light_scale()),
        (7, 1.0)
    );
}

// spec REND-13.3, REND-13.4: QuakeSpasm filters between mip levels and lights fullbrights
#[test]
fn quakespasm_filters_trilinearly_and_glows() {
    assert!(Look::QuakeSpasm.trilinear() && Look::QuakeSpasm.fullbrights());
    assert!(!Look::GlQuake.trilinear() && !Look::GlQuake.fullbrights());
}

// spec REND-13.6: AdaptFovx keeps a 4:3 image's height: 90 across at 4:3, about 100.39 at
// 16:10 and 106.26 at 16:9; GLQuake keeps 90; an aspect that is not positive keeps it too
#[test]
fn the_view_widens_with_the_image() {
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, 4.0 / 3.0), 90.0);
    let wide = Look::QuakeSpasm.fov_x(90.0, 1.6);
    assert!((wide - 100.388_6).abs() < 1e-3, "{wide}");
    let wider = Look::QuakeSpasm.fov_x(90.0, 16.0 / 9.0);
    assert!((wider - 106.260_2).abs() < 1e-3, "{wider}");
    assert!(
        Look::QuakeSpasm.fov_x(90.0, 0.75) < 90.0,
        "a tall image narrows"
    );
    assert_eq!(Look::GlQuake.fov_x(90.0, 1.6), 90.0);
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, 0.0), 90.0);
    assert_eq!(Look::QuakeSpasm.fov_x(90.0, -1.0), 90.0);
}

// spec VIEW-6.4: GLQuake's view rectangle leaves the bar's lines below a full view, centres a
// smaller one above them, widens one under 96 to 96 and takes an intermission as 120
#[test]
fn glquakes_view_leaves_room_for_the_bar() {
    let rect = |size| Look::GlQuake.view_rect([640, 480], size);
    assert_eq!(rect(ViewSize::Playing(120.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(110.0)), [0, 0, 640, 456]);
    assert_eq!(rect(ViewSize::Playing(100.0)), [0, 0, 640, 432]);
    assert_eq!(rect(ViewSize::Playing(50.0)), [160, 96, 320, 240]);
    assert_eq!(rect(ViewSize::Intermission(50.0)), [0, 0, 640, 480]);
    assert_eq!(
        Look::GlQuake.view_rect([200, 150], ViewSize::Playing(30.0)),
        [52, 0, 96, 102]
    );
}

// spec VIEW-6.4: QuakeSpasm's view rectangle leaves no bar and is centred on the screen, in an
// intermission too, and is at least 96 wide
#[test]
fn quakespasms_view_is_centred_on_the_screen() {
    let rect = |size| Look::QuakeSpasm.view_rect([640, 480], size);
    assert_eq!(rect(ViewSize::Playing(120.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(100.0)), [0, 0, 640, 480]);
    assert_eq!(rect(ViewSize::Playing(50.0)), [160, 120, 320, 240]);
    assert_eq!(rect(ViewSize::Intermission(50.0)), [160, 120, 320, 240]);
    assert_eq!(
        Look::QuakeSpasm.view_rect([200, 150], ViewSize::Playing(30.0)),
        [52, 52, 96, 45]
    );
}
