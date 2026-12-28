// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::PathBuf;

use qs_client::{
    BigFont, Connection, HudItem, KeyDest, Menu, MenuKey, MenuSettings, ScreenSettings,
};
use qs_render::{Canvases, Look};
use qs_units::Vec3;
use qs_vfs::MissionPack;

use super::{FRAME, Overlay, Step, ViewScript};
use crate::rand::Rand;

// spec VIEWDIFF-1.1: the first line names the map; blank lines and comments are skipped
// spec VIEWDIFF-1.4: frames, place, fog and shot, in order
#[test]
fn a_script_reads_its_map_and_steps() {
    let script = ViewScript::parse(
        "# e1m1's start\nmap e1m1\n\nframes 72\nplace 480 -352 88 0 90\nfog 0\nshot a.ppm\n",
    )
    .unwrap();
    assert_eq!(script.map, "e1m1");
    assert_eq!(
        script.steps,
        [
            Step::Frames(72),
            Step::Place {
                origin: Vec3::new(480.0, -352.0, 88.0),
                angles: [0.0, 90.0],
            },
            Step::Fog(0.0),
            Step::Shot(PathBuf::from("a.ppm")),
        ]
    );
}

// spec VIEWDIFF-1.5: key takes Key_StringToKeynum's names in any case and a letter or digit,
// and hud stands alone
#[test]
fn a_script_reads_keys_and_the_hud() {
    let script =
        ViewScript::parse("map demo1\nkey enter\nkey DownArrow\nkey Y\nkey 3\nkey escape\nhud\n")
            .unwrap();
    assert_eq!(
        script.steps,
        [
            Step::Key(MenuKey::Enter),
            Step::Key(MenuKey::Down),
            Step::Key(MenuKey::Char(b'y')),
            Step::Key(MenuKey::Char(b'3')),
            Step::Key(MenuKey::Escape),
            Step::Hud,
        ]
    );
    for text in [
        "map demo1\nkey",
        "map demo1\nkey yy",
        "map demo1\nkey ;",
        "map demo1\nhud 1",
    ] {
        assert!(ViewScript::parse(text).is_err(), "{text:?}");
    }
}

// spec VIEWDIFF-1.1: a script that does not start with `map <name>` is refused
// spec VIEWDIFF-1.4: so is any other line, a count that is not a number, a place without five
// finite numbers, a fog without one finite number and a shot without a file
#[test]
fn a_malformed_script_is_refused() {
    for text in [
        "",
        "frames 2",
        "map",
        "map a b",
        "map e1m1\nframes x",
        "map e1m1\nframes -1",
        "map e1m1\nplace 1 2 3 4",
        "map e1m1\nplace 1 2 3 4 5 6",
        "map e1m1\nplace 1 2 3 4 NaN",
        "map e1m1\nshot  ",
        "map e1m1\nfog",
        "map e1m1\nfog x",
        "map e1m1\nfog inf",
        "map e1m1\nfog 0 0.5 0.5 0.7",
        "map e1m1\ncmd god",
    ] {
        assert!(ViewScript::parse(text).is_err(), "{text:?}");
    }
}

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
