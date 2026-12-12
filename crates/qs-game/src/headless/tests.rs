// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_client::{BigFont, Connection, HudItem, KeyDest, Menu, MenuSettings, ScreenSettings};
use qs_render::{Canvases, Look};
use qs_vfs::MissionPack;

use super::{FRAME, Overlay};
use crate::load::Rand;

/// The view oracle's frame.
const SCREEN: [i32; 2] = [320, 240];

/// The options menu's settings, each 0.
fn menu_settings() -> MenuSettings {
    MenuSettings::read(&|_| 0.0, &|_| None)
}

/// How far down the main menu's title is drawn in `overlay`'s next shot.
fn title(overlay: &mut Overlay) -> f32 {
    let hud = overlay.hud(
        SCREEN,
        (Look::QuakeSpasm, &Canvases::default()),
        menu_settings(),
        None,
        &mut Rand::new(),
    );
    hud.menu
        .iter()
        .find_map(|placed| match &placed.item {
            HudItem::Lowered { path, down, .. } if path == "gfx/menu/title0.lmp" => {
                Some(down.get())
            }
            _ => None,
        })
        .unwrap()
}

// spec VIEWDIFF-7.8: a run moves an open menu a frame at each of its frames, as uHexen2's
// `M_Draw` does each frame it draws, and a shot draws it where it is
#[test]
fn the_menu_moves_with_the_frames_and_not_the_shot() {
    let mut overlay = Overlay {
        menu: Menu::hexen2(MissionPack::Absent, BigFont::default()),
        ..Overlay::default()
    };
    overlay.dest = overlay.menu.toggle(KeyDest::Game);
    assert_eq!(overlay.dest, KeyDest::Menu);
    let frames = 18;
    let mut expected = 0.0_f64;
    for _ in 0..frames {
        overlay.frame(
            SCREEN,
            (
                (ScreenSettings::default(), menu_settings()),
                Connection::Connected,
            ),
            (Look::QuakeSpasm, &Canvases::default()),
            &mut Rand::new(),
        );
        expected += ((1.0 - expected) / 0.5 * FRAME).max(0.004);
    }
    let shown = title(&mut overlay);
    assert!(
        (f64::from(shown) - expected).abs() < 1e-4,
        "{shown} {expected}"
    );
    assert_eq!(title(&mut overlay), shown, "a shot moves nothing");
}

// spec VIEWDIFF-1.5: Escape outside the menus does as `togglemenu`, `M_ToggleMenu_f`: the
// console down goes up, and with nothing open the main menu opens
#[test]
fn escape_outside_the_menus_toggles_as_togglemenu_does() {
    let mut overlay = Overlay {
        dest: KeyDest::Console,
        ..Overlay::default()
    };
    overlay.toggle_menu(Connection::Connected);
    assert_eq!(overlay.dest, KeyDest::Game, "the console goes up");
    overlay.toggle_menu(Connection::Connected);
    assert_eq!(overlay.dest, KeyDest::Menu, "the main menu opens");
}
