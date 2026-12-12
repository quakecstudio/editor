// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed index or unwrap is a failed test, and its counters are small"
)]

use qs_vfs::MissionPack;

use super::{
    BigFont, CLASS_NAMES, Credits, Hexen2Settings, MENU_HEXEN2_BINDINGS, MouseLook, MusicType,
    SPECKS, Speck, hexen2_save_comment,
};
use crate::console::{ConsoleHold, KeyDest};
use crate::hud::{Anchor, Fade, Fraction, HudItem, LmpX, Placed};
use crate::menu::SaveSlot;
use crate::menu::{
    MENU_SAVEGAMES, Menu, MenuEvent, MenuFrame, MenuGame, MenuKey, MenuSettings, MenuState,
};
use crate::models::Random;

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// `rand ()` counting up from 1, each draw told apart.
struct Counting(i32);

impl Random for Counting {
    fn rand(&mut self) -> i32 {
        self.0 += 1;
        self.0
    }
}

/// The gold fade with the specks `random` draws.
fn gold(random: &mut dyn Random) -> HudItem {
    HudItem::Fade(Fade::Gold(
        (0..SPECKS).map(|_| Speck::draw(random)).collect(),
    ))
}

/// The settings of a game just started: uHexen2's defaults.
fn defaults() -> MenuSettings {
    MenuSettings {
        viewsize: 100.0,
        gamma: 1.0,
        sensitivity: 3.0,
        bgmvolume: 1.0,
        volume: 0.7,
        forwardspeed: 200.0,
        m_pitch: 0.022,
        lookspring: 0.0,
        lookstrafe: 0.0,
        hexen2: Hexen2Settings {
            music: MusicType::Cd,
            bgmtype: "cd".to_owned(),
            mlook: MouseLook::Released,
            enable_mouse: 1.0,
            crosshair: 0.0,
            chase_active: 0.0,
            playerclass: 1.0,
        },
    }
}

/// What a test's game is: whether a server runs, its settings and the saved games' comments.
struct GameSpec {
    server_active: bool,
    settings: MenuSettings,
    saves: [Option<Vec<u8>>; MENU_SAVEGAMES],
}

impl Default for GameSpec {
    fn default() -> Self {
        Self {
            server_active: false,
            settings: defaults(),
            saves: Default::default(),
        }
    }
}

/// One key bound to every command.
fn one_key(_: &str) -> usize {
    1
}

/// Runs `f` with the game `spec` describes.
fn with_game<R>(spec: &GameSpec, f: impl FnOnce(&MenuGame<'_>) -> R) -> R {
    let saves = || spec.saves.clone();
    let game = MenuGame {
        random: 0,
        server_active: spec.server_active,
        can_save: spec.server_active,
        settings: spec.settings.clone(),
        saves: &saves,
        keys_bound: &one_key,
    };
    f(&game)
}

/// `key` into `menu` in the game `spec` describes.
fn key(menu: &mut Menu, spec: &GameSpec, key: MenuKey) -> (KeyDest, Vec<MenuEvent>) {
    with_game(spec, |game| menu.key(key, game))
}

/// A frame at `realtime`, `frametime` after the last, with the menu's keys.
fn frame(realtime: f64, frametime: f64) -> MenuFrame {
    MenuFrame {
        dest: KeyDest::Menu,
        host_time: realtime,
        realtime,
        frametime: Some(frametime),
        console_down: false,
        console_forced: ConsoleHold::Sliding,
        screen_height: 480,
        settings: defaults(),
        bound: Vec::new(),
    }
}

/// Hexen II's menus with the mission pack or not, every pair of big characters 20 apart.
fn menus(pack: MissionPack) -> Menu {
    Menu::hexen2(pack, BigFont::from_sizes(&[20; 27 * 27]).unwrap())
}

/// Hexen II's main menu, open.
fn main_menu(pack: MissionPack) -> Menu {
    let mut menu = menus(pack);
    assert_eq!(menu.toggle(KeyDest::Game), KeyDest::Menu);
    menu
}

/// The big font's cells `items` draw at row `y`.
fn big_row(items: &[Placed], y: i32) -> Vec<(i32, u8)> {
    items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::BigChar { x, y: at, cell } if at == y => Some((x, cell)),
            _ => None,
        })
        .collect()
}

/// The pictures `items` draw, with where.
fn pictures(items: &[Placed]) -> Vec<(String, LmpX, i32)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Lmp { path, x, y } => Some((path.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

/// The text `items` draw at row `y` in the font's second half, by x.
fn high_text(items: &[Placed], y: i32) -> String {
    let mut chars: Vec<(i32, u8)> = items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::HighChar { x, y: at, ch } if at == y => Some((x, ch)),
            _ => None,
        })
        .collect();
    chars.sort_unstable();
    chars.into_iter().map(|(_, c)| char::from(c)).collect()
}

/// The lowered pictures `items` draw: the path, where across, and how far down.
fn lowered(items: &[Placed]) -> Vec<(String, LmpX, f32)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Lowered { path, x, down } => Some((path.clone(), *x, down.get())),
            _ => None,
        })
        .collect()
}

// spec H2-27.1: fontsize.lmp is 27 by 27 signed chars, any other size measured instead; a
// big string draws A to Z and / by their cells, moves on by the pair's width, 3 more for C
// before P, 32 for a space it does not draw, and 0 after any other character
#[test]
fn the_big_font_draws_by_its_widths() {
    assert_eq!(BigFont::from_sizes(&[0; 27 * 27 - 1]), None);
    assert_eq!(BigFont::from_sizes(&[0; 27 * 27 + 1]), None);
    let mut sizes = [10_u8; 27 * 27];
    sizes[usize::from(b'C' - b'A') * 27 + usize::from(b'P' - b'A')] = 0xfe;
    let font = BigFont::from_sizes(&sizes).unwrap();
    let mut out = Vec::new();
    font.string(&mut out, 72, 60, "AB CP/1Z");
    assert_eq!(
        big_row(&out, 60),
        [(72, 0), (82, 1), (114, 2), (115, 15), (125, 26), (125, 25)],
        "B and / move 0 before a character not drawn; the space 32; C then P -2 + 3"
    );
    assert!(out.iter().all(|p| p.anchor == Anchor::Centered));
}

// spec H2-27.1: M_BuildBigCharWidth: the first character's widest ink plus one, less how far
// the second comes in before a row of the two is closer than 15 pixels; no ink leaves 20 apart
#[test]
fn the_big_font_measures_its_pixels() {
    let width = 160;
    let mut pixels = vec![0_u8; width * 80];
    // A, cell 0: a column of ink at x 4 on every row; B, cell 1: one at x 2.
    for y in 0..19 {
        pixels[y * width + 4] = 1;
        pixels[y * width + 20 + 2] = 1;
    }
    let font = BigFont::measure(width, &pixels);
    // A's widest ink is 4, so 5; B's ink starts 2 in, 4 - 2 = 2 is under 15, so B comes in
    // until 4 - (2 - k) >= 15, k = 13: 5 - 13.
    assert_eq!(font.widths[0][1], -8);
    // An empty cell's rows are 20 after, so B, 2 in, is 15 apart at once.
    assert_eq!(font.widths[2][1], 1);
    // Two empty cells: 20 after and 19 before, 14 steps closer.
    assert_eq!(BigFont::measure(width, &[]).widths[0][0], -13);
}

// spec H2-27.2: the title slides down in half a second, at least 0.004 a frame, the plaque in
// 0.15 at least 0.02; another menu's title waits for the shown one to slide up first, and the
// main menu opening slides both in again; the keys menu has no plaque
#[test]
fn the_titles_scroll_in_and_out() {
    let mut menu = main_menu(MissionPack::Absent);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(
        lowered(&items),
        [
            ("gfx/menu/title0.lmp".to_owned(), LmpX::Centred, 0.004),
            ("gfx/menu/hplaque.lmp".to_owned(), LmpX::At(10), 0.02)
        ],
        "each moves its least step in a frame of no time"
    );
    let (items, _) = menu.draw(&frame(0.1, 0.1), &mut NoRand);
    let moved = lowered(&items);
    let title = 0.004 + 0.996 / 0.5 * 0.1;
    let logo = 0.02 + 0.98 / 0.15 * 0.1;
    assert!((moved[0].2 - title).abs() < 1e-6, "{moved:?}");
    assert!((moved[1].2 - logo).abs() < 1e-6, "{moved:?}");
    let (items, _) = menu.draw(&frame(0.1, 0.0), &mut NoRand);
    assert!(
        (lowered(&items)[0].2 - (title + 0.004)).abs() < 1e-6,
        "the least step"
    );
    for _ in 0..50 {
        menu.draw(&frame(0.2, 0.1), &mut NoRand);
    }
    let (items, _) = menu.draw(&frame(0.2, 0.1), &mut NoRand);
    assert_eq!(lowered(&items)[0].2, 1.0);
    assert_eq!(lowered(&items)[1].2, 1.0);
    // Options: the main menu's title slides up first.
    menu.state = MenuState::Options;
    let (items, _) = menu.draw(&frame(0.3, 0.03), &mut NoRand);
    assert_eq!(
        lowered(&items)[0],
        ("gfx/menu/title0.lmp".to_owned(), LmpX::Centred, 1.0),
        "the new name sets the title going up, from the next frame"
    );
    let (items, _) = menu.draw(&frame(0.3, 0.03), &mut NoRand);
    assert_eq!(lowered(&items)[0].0, "gfx/menu/title0.lmp");
    assert!(lowered(&items)[0].2 < 1.0);
    for _ in 0..20 {
        menu.draw(&frame(0.3, 0.03), &mut NoRand);
    }
    let (items, _) = menu.draw(&frame(0.3, 0.03), &mut NoRand);
    assert_eq!(lowered(&items)[0].0, "gfx/menu/title3.lmp");
    menu.state = MenuState::Keys;
    let (items, _) = menu.draw(&frame(0.3, 0.03), &mut NoRand);
    assert_eq!(lowered(&items).len(), 1, "no plaque in the keys menu");
    menu.toggle(KeyDest::Menu);
    let (items, _) = menu.draw(&frame(0.3, 0.0), &mut NoRand);
    assert_eq!(
        lowered(&items)[1].2,
        0.02,
        "the plaque slides in again, from 0"
    );
    assert_eq!(Fraction::new(0.5).get(), 0.5);
}

// spec H2-27.3: the main menu's five items in the big font from 72, 60 a row of 20, the
// spinning cursor at 43, 54 + 20 * item by realtime * 10; raven/menu1.wav moves it and Enter
// opens single player, options, help or the quit screen; multiplayer stays put; Escape
// closes it, restarting the music when the options changed its type
#[test]
fn the_main_menu_opens_its_items() {
    let spec = GameSpec::default();
    let mut menu = main_menu(MissionPack::Absent);
    let (items, events) = menu.draw(&frame(1.25, 0.0), &mut NoRand);
    assert_eq!(events, [MenuEvent::Sound("raven/menu2.wav")]);
    assert_eq!(big_row(&items, 60).first(), Some(&(72, 18)), "S");
    assert_eq!(big_row(&items, 140).first(), Some(&(72, 16)), "Q");
    assert!(pictures(&items).contains(&("gfx/menu/menudot5.lmp".to_owned(), LmpX::At(43), 54)));
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Up),
        (KeyDest::Menu, vec![MenuEvent::Sound("raven/menu1.wav")])
    );
    assert_eq!(menu.main_cursor, 4);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert!(pictures(&items).contains(&("gfx/menu/menudot1.lmp".to_owned(), LmpX::At(43), 134)));
    menu.main_cursor = 1;
    assert_eq!(key(&mut menu, &spec, MenuKey::Enter).0, KeyDest::Menu);
    assert_eq!(menu.state, MenuState::Main, "no multiplayer menu");
    menu.main_cursor = 3;
    key(&mut menu, &spec, MenuKey::Enter);
    assert_eq!(menu.state, MenuState::Help);
    menu.state = MenuState::Main;
    menu.main_cursor = 4;
    key(&mut menu, &spec, MenuKey::Enter);
    assert_eq!(menu.state, MenuState::Quit);
    menu.state = MenuState::Main;
    menu.main_cursor = 2;
    key(&mut menu, &spec, MenuKey::Enter);
    assert_eq!(menu.state, MenuState::Options);
    menu.state = MenuState::Main;
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Escape),
        (KeyDest::Game, Vec::new())
    );
    // The options opened on the CD; the main menu closes on midi.
    menu.toggle(KeyDest::Game);
    key(&mut menu, &spec, MenuKey::Enter);
    let midi = GameSpec {
        settings: MenuSettings {
            hexen2: Hexen2Settings {
                music: MusicType::AllCodecs,
                bgmtype: "midi".to_owned(),
                ..defaults().hexen2
            },
            ..defaults()
        },
        ..GameSpec::default()
    };
    menu.state = MenuState::Main;
    assert_eq!(
        key(&mut menu, &midi, MenuKey::Escape),
        (KeyDest::Game, vec![MenuEvent::RestartMusic])
    );
    menu.toggle(KeyDest::Game);
    assert_eq!(
        key(&mut menu, &midi, MenuKey::Escape),
        (KeyDest::Game, Vec::new()),
        "the type is noted again only when the options open"
    );
    // "`strcmp(old_bgmtype,bgmtype.string)`": `bgm_extmusic` alone does not restart it.
    menu.toggle(KeyDest::Game);
    key(&mut menu, &midi, MenuKey::Enter);
    let midi_only = GameSpec {
        settings: MenuSettings {
            hexen2: Hexen2Settings {
                music: MusicType::MidiOnly,
                ..midi.settings.hexen2.clone()
            },
            ..midi.settings.clone()
        },
        ..GameSpec::default()
    };
    menu.state = MenuState::Main;
    assert_eq!(
        key(&mut menu, &midi_only, MenuKey::Escape),
        (KeyDest::Game, Vec::new())
    );
}

// spec H2-27.4: menu_singleplayer sets timelimit 0; NEW GAME, LOAD and SAVE, and with the
// mission pack NEW MISSION, LOAD, SAVE, OLD MISSION and VIEW INTRO, which plays t9; a new
// game asks first while a server runs, then disconnects, plays one player in single player
// and opens the class menu
#[test]
fn the_single_player_menu_starts_a_game() {
    let mut menu = menus(MissionPack::Absent);
    let (dest, events) = menu.single_player();
    assert_eq!(dest, KeyDest::Menu);
    assert_eq!(
        events,
        [MenuEvent::Set {
            name: "timelimit",
            value: 0.0
        }]
    );
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(big_row(&items, 60).len(), 7, "NEW GAME");
    assert!(big_row(&items, 120).is_empty(), "three items");
    let idle = GameSpec::default();
    key(&mut menu, &idle, MenuKey::Up);
    assert_eq!(menu.singleplayer_cursor, 2);
    menu.singleplayer_cursor = 0;
    let (dest, events) = key(&mut menu, &idle, MenuKey::Enter);
    assert_eq!(dest, KeyDest::Menu);
    assert_eq!(
        events,
        ["maxplayers 1", "coop 0", "deathmatch 0"].map(|l| MenuEvent::Run(l.to_owned()))
    );
    assert_eq!(menu.state, MenuState::Class);
    let playing = GameSpec {
        server_active: true,
        ..GameSpec::default()
    };
    menu.single_player();
    key(&mut menu, &playing, MenuKey::Enter);
    assert_eq!(menu.state, MenuState::NewGame);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(items[0].item, gold(&mut NoRand));
    assert_eq!(
        key(&mut menu, &playing, MenuKey::Char(b'n')).0,
        KeyDest::Menu
    );
    assert_eq!(menu.state, MenuState::SinglePlayer);
    key(&mut menu, &playing, MenuKey::Enter);
    let (_, events) = key(&mut menu, &playing, MenuKey::Char(b'Y'));
    assert_eq!(events[0], MenuEvent::Run("disconnect".to_owned()));
    assert_eq!(menu.state, MenuState::Class);

    let mut pack = menus(MissionPack::Present);
    pack.single_player();
    let (items, _) = pack.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(big_row(&items, 60).len(), 10, "NEW MISSION");
    assert_eq!(big_row(&items, 140).len(), 9, "VIEW INTRO");
    key(&mut pack, &idle, MenuKey::Up);
    assert_eq!(pack.singleplayer_cursor, 4);
    assert_eq!(
        key(&mut pack, &idle, MenuKey::Enter),
        (
            KeyDest::Game,
            vec![MenuEvent::Run("playdemo t9".to_owned())]
        )
    );
}

// spec H2-27.5: the class menu shows the four classes, and the demoness only for the mission
// pack's new mission, each portrait at 251, 75 in its frame at 242, 54; Enter runs
// playerclass and goes on to the difficulty, or closes after menu_class; the arrows left and
// right do nothing, Escape goes back, any other key closes the menus
#[test]
fn the_class_menu_chooses_a_class() {
    let idle = GameSpec::default();
    let mut pack = menus(MissionPack::Present);
    pack.single_player();
    key(&mut pack, &idle, MenuKey::Enter);
    assert_eq!(
        pack.hexen2.classes(),
        5,
        "a new mission offers the demoness"
    );
    pack.single_player();
    pack.singleplayer_cursor = 3;
    key(&mut pack, &idle, MenuKey::Enter);
    assert_eq!(pack.hexen2.classes(), 4, "the old mission does not");
    let mut menu = menus(MissionPack::Absent);
    menu.single_player();
    key(&mut menu, &idle, MenuKey::Enter);
    key(&mut menu, &idle, MenuKey::Up);
    assert_eq!(menu.hexen2.class_cursor, 3);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    let pictures = pictures(&items);
    assert!(pictures.contains(&("gfx/cport4.lmp".to_owned(), LmpX::At(251), 75)));
    assert!(pictures.contains(&("gfx/menu/frame.lmp".to_owned(), LmpX::At(242), 54)));
    assert!(big_row(&items, 140).is_empty(), "four classes");
    assert_eq!(CLASS_NAMES[4], "DEMONESS");
    assert_eq!(
        key(&mut menu, &idle, MenuKey::Left),
        (KeyDest::Menu, Vec::new())
    );
    assert_eq!(
        key(&mut menu, &idle, MenuKey::Enter),
        (
            KeyDest::Menu,
            vec![MenuEvent::Run("playerclass 4".to_owned())]
        )
    );
    assert_eq!(menu.state, MenuState::Difficulty);
    menu.state = MenuState::Class;
    assert_eq!(key(&mut menu, &idle, MenuKey::Char(b'x')).0, KeyDest::Game);
    assert_eq!(menu.state, MenuState::None);
    menu.state = MenuState::Class;
    key(&mut menu, &idle, MenuKey::Escape);
    assert_eq!(menu.state, MenuState::SinglePlayer);
    assert_eq!(menu.class(), KeyDest::Menu);
    assert_eq!(
        key(&mut menu, &idle, MenuKey::Enter),
        (
            KeyDest::Game,
            vec![MenuEvent::Run("playerclass 4".to_owned())]
        )
    );
}

// spec H2-27.6: the difficulty menu names the skills for _cl_playerclass, the last class's
// outside 1 to 5 and the game's last without the mission pack; Enter sets skill and starts
// demo1 after a wait, or the mission pack's new mission with its intermission; Escape goes
// back to the classes
#[test]
fn the_difficulty_menu_starts_the_level() {
    let idle = GameSpec::default();
    let menu = menus(MissionPack::Absent);
    assert_eq!(menu.hexen2.setup_class(1.0), 0);
    assert_eq!(menu.hexen2.setup_class(4.9), 3);
    assert_eq!(
        menu.hexen2.setup_class(5.0),
        3,
        "no demoness without the pack"
    );
    assert_eq!(menu.hexen2.setup_class(0.0), 3);
    assert_eq!(menu.hexen2.setup_class(-1.0), 3);
    assert_eq!(menus(MissionPack::Present).hexen2.setup_class(0.0), 4);
    assert_eq!(menus(MissionPack::Present).hexen2.setup_class(6.0), 4);
    let mut menu = menus(MissionPack::Absent);
    menu.single_player();
    key(&mut menu, &idle, MenuKey::Enter);
    key(&mut menu, &idle, MenuKey::Enter);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(big_row(&items, 120).len(), 4, "the paladin's fourth, LORD");
    key(&mut menu, &idle, MenuKey::Down);
    assert_eq!(
        key(&mut menu, &idle, MenuKey::Enter),
        (
            KeyDest::Game,
            vec![
                MenuEvent::Set {
                    name: "skill",
                    value: 1.0
                },
                MenuEvent::Run("wait".to_owned()),
                MenuEvent::Run("map demo1".to_owned()),
            ]
        )
    );
    assert_eq!(menu.state, MenuState::None);
    let mut pack = menus(MissionPack::Present);
    pack.single_player();
    key(&mut pack, &idle, MenuKey::Enter);
    key(&mut pack, &idle, MenuKey::Enter);
    key(&mut pack, &idle, MenuKey::Escape);
    assert_eq!(pack.state, MenuState::Class);
    key(&mut pack, &idle, MenuKey::Enter);
    assert_eq!(
        key(&mut pack, &idle, MenuKey::Enter).1,
        [
            MenuEvent::Set {
                name: "skill",
                value: 0.0
            },
            MenuEvent::MissionPackStart
        ]
    );
}

// spec H2-27.7: info.dat's version must be 5 and its comment is the first 39 characters of a
// word, each _ a space; the slots list at 16, 60 + 8 * slot; Delete asks before a saved game
// is deleted and y deletes it, for the slots to be scanned again
#[test]
fn the_load_menu_reads_and_deletes_saves() {
    assert_eq!(
        hexen2_save_comment(b"5\nthe_village\n"),
        Some(b"the village".to_vec())
    );
    assert_eq!(hexen2_save_comment(b"  +5 a"), Some(b"a".to_vec()));
    assert_eq!(hexen2_save_comment(b"4\nold\n"), None);
    assert_eq!(hexen2_save_comment(b"5\n\n"), None);
    assert_eq!(hexen2_save_comment(b"x\n"), None);
    assert_eq!(hexen2_save_comment(b""), None);
    let long = [b'a'; 60];
    assert_eq!(
        hexen2_save_comment(&[b"5 ", &long[..]].concat()).map(|c| c.len()),
        Some(39)
    );
    let mut saves: [Option<Vec<u8>>; MENU_SAVEGAMES] = Default::default();
    saves[1] = Some(b"5\ndemo1\n".to_vec());
    let spec = GameSpec {
        saves,
        ..GameSpec::default()
    };
    let mut menu = menus(MissionPack::Absent);
    with_game(&spec, |game| menu.load(game));
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(high_text(&items, 60), "--- UNUSED SLOT ---");
    assert_eq!(high_text(&items, 68), "demo1");
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Delete),
        (KeyDest::Menu, vec![MenuEvent::Sound("raven/menu2.wav")])
    );
    assert_eq!(menu.state, MenuState::Load, "nothing to delete");
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Enter),
        (KeyDest::Menu, vec![MenuEvent::Sound("raven/menu2.wav")])
    );
    key(&mut menu, &spec, MenuKey::Down);
    key(&mut menu, &spec, MenuKey::Delete);
    assert_eq!(menu.state, MenuState::DeleteSave);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(items[0].item, gold(&mut NoRand));
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Escape),
        (KeyDest::Menu, Vec::new())
    );
    assert_eq!(menu.state, MenuState::Load);
    key(&mut menu, &spec, MenuKey::Delete);
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Char(b'y')),
        (KeyDest::Menu, vec![MenuEvent::DeleteSave(SaveSlot::new(1))])
    );
    assert_eq!(menu.state, MenuState::Load);
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Enter),
        (
            KeyDest::Game,
            vec![
                MenuEvent::Sound("raven/menu2.wav"),
                MenuEvent::Run("load s1".to_owned())
            ]
        )
    );
}

// spec H2-27.14: the options' labels right-aligned to 22 columns, the music type's words and
// the checkboxes at 220; the music type steps through ALL CODECS, MIDI ONLY, CD and None as
// menu.c sets bgmtype and bgm_extmusic; the view size moves by 10 within 30 and 130; the
// mouse look runs +mlook or -mlook; the toggles set 1 or 0; the video row is skipped
#[test]
fn the_options_set_hexen2s_settings() {
    assert_eq!(MusicType::read("MIDI", 0.0), MusicType::MidiOnly);
    assert_eq!(MusicType::read("midi", 1.0), MusicType::AllCodecs);
    // `bgm_extmusic.integer`: 0.5 is 0.
    assert_eq!(MusicType::read("midi", 0.5), MusicType::MidiOnly);
    assert_eq!(MusicType::read("Cd", 0.0), MusicType::Cd);
    assert_eq!(MusicType::read("", 1.0), MusicType::None);
    let settings = Hexen2Settings::read(
        &|name| if name == "bgm_extmusic" { 0.0 } else { 1.0 },
        &|name| (name == "bgmtype").then(|| "midi".to_owned()),
    );
    assert_eq!(settings.music, MusicType::MidiOnly);
    assert_eq!(settings.mlook, MouseLook::Released);
    let steps = |music: MusicType, dir: i32| {
        let mut events = Vec::new();
        music.step(dir, &mut events);
        events
    };
    let run = |lines: &[&str]| -> Vec<MenuEvent> {
        lines
            .iter()
            .map(|l| MenuEvent::Run((*l).to_owned()))
            .collect()
    };
    assert_eq!(
        steps(MusicType::Cd, -1),
        run(&["bgmtype midi", "bgm_extmusic 1"])
    );
    assert_eq!(steps(MusicType::Cd, 1), run(&["bgmtype none"]));
    assert_eq!(steps(MusicType::AllCodecs, -1), run(&["bgm_extmusic 0"]));
    assert_eq!(steps(MusicType::AllCodecs, 1), run(&["bgmtype cd"]));
    assert_eq!(steps(MusicType::MidiOnly, -1), run(&["bgmtype none"]));
    assert_eq!(steps(MusicType::MidiOnly, 1), run(&["bgm_extmusic 1"]));
    assert_eq!(steps(MusicType::None, -1), run(&["bgmtype cd"]));
    assert_eq!(
        steps(MusicType::None, 1),
        run(&["bgm_extmusic 0", "bgmtype midi"])
    );

    let spec = GameSpec::default();
    let mut menu = menus(MissionPack::Absent);
    with_game(&spec, |game| menu.options(game));
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(high_text(&items, 60), "Customize controls");
    assert_eq!(high_text(&items, 108), "Music TypeCD");
    assert_eq!(high_text(&items, 132), "Always Runoff");
    menu.options_cursor = 3;
    let mut wide = GameSpec::default();
    wide.settings.viewsize = 125.0;
    assert_eq!(
        key(&mut menu, &wide, MenuKey::Right).1,
        [
            MenuEvent::Sound("raven/menu3.wav"),
            MenuEvent::Set {
                name: "viewsize",
                value: 130.0
            }
        ]
    );
    menu.options_cursor = 11;
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Left).1[1],
        MenuEvent::Run("+mlook".to_owned())
    );
    menu.options_cursor = 12;
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Enter).1[1],
        MenuEvent::Set {
            name: "_enable_mouse",
            value: 0.0
        }
    );
    menu.options_cursor = 14;
    key(&mut menu, &spec, MenuKey::Down);
    assert_eq!(menu.options_cursor, 0, "past the video row");
    key(&mut menu, &spec, MenuKey::Up);
    assert_eq!(menu.options_cursor, 14, "back over it");
    menu.options_cursor = 2;
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Enter).1,
        [MenuEvent::Run("exec default.cfg".to_owned())]
    );
    menu.options_cursor = 1;
    assert_eq!(key(&mut menu, &spec, MenuKey::Enter).0, KeyDest::Console);
}

// spec H2-27.14: the keys menu binds Hexen II's 42 commands, 14 shown at a time with arrows
// when more are above or below, the list scrolled to keep the cursor shown
#[test]
fn the_keys_menu_scrolls_hexen2s_commands() {
    let spec = GameSpec::default();
    let mut menu = menus(MissionPack::Absent);
    assert_eq!(menu.keys(), KeyDest::Menu);
    assert_eq!(menu.bindings(), &MENU_HEXEN2_BINDINGS);
    assert_eq!(Menu::new().bindings().len(), 18);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    let arrows: Vec<i32> = items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Char {
                x: 6,
                y,
                ch: 128 | 129,
            } => Some(y),
            _ => None,
        })
        .collect();
    assert_eq!(arrows, [184], "only the arrow down");
    key(&mut menu, &spec, MenuKey::Up);
    assert_eq!(menu.keys_cursor, 41);
    assert_eq!(menu.hexen2.keys_top, 28);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(
        high_text(&items, 80 + 13 * 8)
            .trim_end_matches('?')
            .trim_end(),
        MENU_HEXEN2_BINDINGS[41].1
    );
    key(&mut menu, &spec, MenuKey::Down);
    assert_eq!((menu.keys_cursor, menu.hexen2.keys_top), (0, 0));
    assert_eq!(
        key(&mut menu, &spec, MenuKey::Delete).1,
        [
            MenuEvent::Sound("raven/menu2.wav"),
            MenuEvent::Unbind(MENU_HEXEN2_BINDINGS[0].0)
        ]
    );
    key(&mut menu, &spec, MenuKey::Enter);
    assert!(menu.grabbing());
    assert_eq!(menu.click_sound(), "raven/menu1.wav");
}

// spec H2-27.9: help is five pages drawn over the whole screen, the arrows turning them round
#[test]
fn help_turns_five_pages() {
    let spec = GameSpec::default();
    let mut menu = menus(MissionPack::Absent);
    menu.help();
    key(&mut menu, &spec, MenuKey::Left);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert!(items.contains(&Placed {
        anchor: Anchor::Screen,
        item: HudItem::Backdrop {
            path: "gfx/menu/help05.lmp".to_owned()
        }
    }));
    key(&mut menu, &spec, MenuKey::Right);
    assert_eq!(menu.help_page, 0);
    assert_eq!(key(&mut menu, &spec, MenuKey::Escape).0, KeyDest::Menu);
    assert_eq!(menu.state, MenuState::Main);
}

// spec H2-27.10: the quit screen scrolls the credits at 1.75 lines a second; after two passes
// it scrolls the second credits, the mission pack's CD track 12 with them, and plays
// rj/steve.wav once past line 55
#[test]
fn the_quit_screen_scrolls_the_credits() {
    let mut menu = main_menu(MissionPack::Present);
    menu.quit(KeyDest::Menu, 0);
    let (items, _) = menu.draw(&frame(0.0, 1.0), &mut NoRand);
    assert_eq!(menu.hexen2.scroll.line, 1.75);
    assert!(high_text(&items, 12).contains("Hexen II"));
    let pass = f64::from(u32::try_from(menu.hexen2.credits().len() + 16 + 2).unwrap()) / 1.75 + 1.0;
    let (_, events) = menu.draw(&frame(0.0, pass), &mut NoRand);
    assert_eq!(menu.hexen2.scroll.times, 1);
    assert!(!events.contains(&MenuEvent::PlayCd { track: 12 }));
    let (_, events) = menu.draw(&frame(0.0, pass), &mut NoRand);
    assert_eq!(menu.hexen2.scroll.credits, Credits::Second);
    assert!(events.contains(&MenuEvent::PlayCd { track: 12 }));
    let (_, events) = menu.draw(&frame(0.0, 56.0 / 1.75), &mut NoRand);
    assert!(events.contains(&MenuEvent::Sound("rj/steve.wav")));
    let (_, events) = menu.draw(&frame(0.0, 0.1), &mut NoRand);
    assert!(!events.contains(&MenuEvent::Sound("rj/steve.wav")), "once");
    let line = menu.hexen2.scroll.line;
    menu.quit(KeyDest::Menu, 0);
    assert_eq!(
        menu.hexen2.scroll.line, line,
        "a quit already shown is kept"
    );
    menu.state = MenuState::Main;
    menu.quit(KeyDest::Menu, 0);
    assert_eq!(menu.hexen2.scroll.line, 0.0, "a new quit starts over");
    let mut plain = main_menu(MissionPack::Absent);
    plain.quit(KeyDest::Menu, 0);
    plain.draw(&frame(0.0, pass), &mut NoRand);
    let (_, events) = plain.draw(&frame(0.0, pass * 2.0), &mut NoRand);
    assert!(
        !events.contains(&MenuEvent::PlayCd { track: 12 }),
        "no pack, no CD"
    );
}

// spec H2-27.13: Hexen II's fade is gold with 40 specks, each four `rand ()` draws in the order
// left, top, width, height
#[test]
fn the_fade_draws_forty_specks_of_four_rands() {
    let mut menu = main_menu(MissionPack::Absent);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut Counting(0));
    let specks: Vec<Speck> = (0..40)
        .map(|n: i32| Speck([1, 2, 3, 4].map(|k| n * 4 + k)))
        .collect();
    assert_eq!(specks[39], Speck([157, 158, 159, 160]));
    assert_eq!(items[0].item, HudItem::Fade(Fade::Gold(specks)));
}

// spec H2-27.13: a speck starts `rand () % side - 20` and spans `rand () % 40 + 20`, each corner
// held to the screen
#[test]
fn a_speck_is_clamped_to_the_screen() {
    let screen = [320, 240];
    assert_eq!(Speck([0, 0, 0, 0]).corners(screen), [[0, 0], [0, 0]]);
    assert_eq!(
        Speck([100, 50, 39, 41]).corners(screen),
        [[80, 30], [139, 51]]
    );
    assert_eq!(
        Speck([319, 239, 39, 39]).corners(screen),
        [[299, 219], [320, 240]]
    );
    assert_eq!(
        Speck([320 + 30, 240 + 25, 40, 80]).corners(screen),
        [[10, 5], [30, 25]],
        "the draws wrap at the screen's size and at 40"
    );
    assert_eq!(
        Speck([5, 5, 5, 5]).corners([0, 0]),
        [[0, 0], [0, 0]],
        "no screen"
    );
}

// spec H2-27.12: Hexen II's menu is drawn from the screen's top, its columns centred across
#[test]
fn the_menu_is_placed_from_the_top() {
    let mut menu = main_menu(MissionPack::Absent);
    let (items, _) = menu.draw(&frame(0.0, 0.0), &mut NoRand);
    assert_eq!(
        items[0].anchor,
        Anchor::Screen,
        "the fade covers the screen"
    );
    assert!(items.len() > 1);
    for placed in &items[1..] {
        assert_eq!(placed.anchor, Anchor::Top, "{placed:?}");
    }
}
