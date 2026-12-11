// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(clippy::indexing_slicing, reason = "test code: the items a test drew")]

use qs_sim::BarCommand;

use crate::console::KeyDest;

use super::*;

const SCREEN: [i32; 2] = [640, 480];
/// `(vid.width-320)>>1` on [`SCREEN`].
const CENTRE: i32 = 160;
/// `vid.height-46`: the bar's top at rest.
const TOP: i32 = 434;

/// What a bar reads, spelled out by each test only along its axis.
struct Spec<'a> {
    values: BarValues,
    class: i32,
    mission_pack: MissionPack,
    gametype: i32,
    scores: &'a [Score],
    classes: &'a [u8],
    viewentity: usize,
    king_of_hill: i32,
    puzzle_pieces: &'a [Vec<u8>],
    strings: &'a [Vec<u8>],
    puzzles: Option<&'a PuzzleNames>,
    screen: [i32; 2],
    time: f32,
    frametime: f32,
    viewsize: i32,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            values: BarValues {
                health: 100.0,
                max_health: 100.0,
                max_mana: 100.0,
                ..BarValues::default()
            },
            class: 1,
            mission_pack: MissionPack::Absent,
            gametype: 0,
            scores: &[],
            classes: &[],
            viewentity: 1,
            king_of_hill: 0,
            puzzle_pieces: &[],
            strings: &[],
            puzzles: None,
            screen: SCREEN,
            time: 0.0,
            frametime: 0.0,
            viewsize: 100,
        }
    }
}

impl Spec<'_> {
    /// The bar drawn once from `state`.
    fn draw(&self, state: &mut BarState) -> Vec<Placed> {
        let none = PuzzleNames::default();
        Hexen2Bar {
            screen: self.screen,
            time: self.time,
            frametime: self.frametime,
            values: &self.values,
            class: self.class,
            mission_pack: self.mission_pack,
            gametype: self.gametype,
            scores: self.scores,
            classes: self.classes,
            viewentity: self.viewentity,
            king_of_hill: self.king_of_hill,
            puzzle_pieces: self.puzzle_pieces,
            strings: self.strings,
            puzzles: self.puzzles.unwrap_or(&none),
            class_colors: None,
            viewsize: self.viewsize,
            barspeed: 5.0,
        }
        .status_bar(state)
    }
}

/// Where each `path` picture is drawn on the screen.
fn at(items: &[Placed], path: &str) -> Vec<(i32, i32)> {
    items
        .iter()
        .filter_map(|p| match (&p.anchor, &p.item) {
            (
                Anchor::Screen,
                HudItem::Lmp {
                    path: p,
                    x: LmpX::At(x),
                    y,
                },
            ) if p == path => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

/// The `gfx.wad` pictures drawn, by name and place.
fn wad(items: &[Placed]) -> Vec<(String, i32, i32)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Pic { name, x, y } => Some((name.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

/// The text of the small characters drawn on row `y`.
fn small_text(items: &[Placed], y: i32) -> String {
    items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::SmallChar { y: row, ch, .. } if row == y => Some(char::from(ch)),
            _ => None,
        })
        .collect()
}

fn pic(name: &str, x: i32, y: i32) -> (String, i32, i32) {
    (name.to_owned(), x, y)
}

// spec H2-23.2: at rest the bumps, the top bar, the manas, the health, the chain and the
// armour class, Sbar_DrawPic's x centred on 320 and y below vid.height-BarHeight.
#[test]
fn the_top_bar_is_laid_out_at_rest() {
    let spec = Spec {
        values: BarValues {
            bluemana: 50.0,
            greenmana: -4.0,
            ..Spec::default().values
        },
        ..Spec::default()
    };
    let items = spec.draw(&mut BarState::new());
    assert_eq!(at(&items, "gfx/topbumpl.lmp"), [(CENTRE, TOP - 23)]);
    assert_eq!(at(&items, "gfx/topbumpm.lmp"), [(CENTRE + 138, TOP - 8)]);
    assert_eq!(at(&items, "gfx/topbumpr.lmp"), [(CENTRE + 269, TOP - 23)]);
    assert_eq!(at(&items, "gfx/topbar1.lmp"), [(CENTRE, TOP)]);
    assert_eq!(at(&items, "gfx/topbar2.lmp"), [(CENTRE + 160, TOP)]);
    assert_eq!(small_text(&items, TOP + 22), "050000");
    // "`26-(int)((50*18.0)/100+0.5)`" is 17.
    assert_eq!(at(&items, "gfx/bmana.lmp"), [(CENTRE + 190, TOP + 17)]);
    assert_eq!(at(&items, "gfx/bmanacov.lmp"), [(CENTRE + 190, TOP + 27)]);
    assert!(at(&items, "gfx/gmana.lmp").is_empty(), "no mana, no vial");
    assert_eq!(
        wad(&items),
        [
            pic("num_1", CENTRE + 58, TOP + 14),
            pic("num_0", CENTRE + 71, TOP + 14),
            pic("num_0", CENTRE + 84, TOP + 14),
            pic("num_0", CENTRE + 111, TOP + 14),
        ]
    );
    assert_eq!(at(&items, "gfx/hpchain.lmp"), [(CENTRE + 45, TOP + 38)]);
    assert_eq!(at(&items, "gfx/hpgem.lmp"), [(CENTRE + 45, TOP + 36)]);
    assert_eq!(at(&items, "gfx/chnlcov.lmp"), [(CENTRE + 43, TOP + 36)]);
    assert_eq!(at(&items, "gfx/chnrcov.lmp"), [(CENTRE + 267, TOP + 36)]);
    assert!(at(&items, "gfx/btmbar1.lmp").is_empty());
}

// spec H2-23.2: Sbar_DrawNum draws the last digits, centred when fewer, the minus num_minus;
// health below -99 is drawn as -99.
#[test]
fn numbers_keep_their_last_digits() {
    let health = |health: f32| {
        let spec = Spec {
            values: BarValues {
                health,
                ..Spec::default().values
            },
            ..Spec::default()
        };
        let items = spec.draw(&mut BarState::new());
        wad(&items).into_iter().take(3).collect::<Vec<_>>()
    };
    assert_eq!(health(5.9)[0], pic("num_5", CENTRE + 71, TOP + 14));
    assert_eq!(
        health(-150.0),
        [
            pic("num_minus", CENTRE + 58, TOP + 14),
            pic("num_9", CENTRE + 71, TOP + 14),
            pic("num_9", CENTRE + 84, TOP + 14),
        ]
    );
    let names: Vec<_> = health(1234.0).into_iter().map(|(n, ..)| n).collect();
    assert_eq!(names, ["num_2", "num_3", "num_4"]);
}

// spec H2-23.2: CalcAC adds each piece's class bonus and its points over 5, cut to an int
// at each step; a class outside 1 to 5 takes index 1, and the mission pack's test never
// holds for the Demoness.
#[test]
fn the_armour_class_truncates_each_step() {
    let values = BarValues {
        armor: Armor {
            bracer: 7.0,
            helmet: 3.0,
            ..Armor::default()
        },
        ..BarValues::default()
    };
    assert_eq!(
        values.armor_class(4, MissionPack::Absent),
        11,
        "2 + 1.4, then 8 + 0.6"
    );
    assert_eq!(values.armor_class(0, MissionPack::Absent), 8 + 1 + 2);
    assert_eq!(values.armor_class(9, MissionPack::Absent), 8 + 1 + 2);
    assert_eq!(values.armor_class(5, MissionPack::Absent), 11);
    let amulet = BarValues {
        armor: Armor {
            amulet: 10.0,
            ..Armor::default()
        },
        ..BarValues::default()
    };
    assert_eq!(amulet.armor_class(1, MissionPack::Present), 10);
    assert_eq!(BarValues::default().armor_class(1, MissionPack::Absent), 0);
}

// spec H2-23.2: a mana is held to 0 and max_mana.
#[test]
fn mana_is_held_to_its_most() {
    let values = BarValues {
        max_mana: 100.0,
        ..BarValues::default()
    };
    assert_eq!(
        [values.mana(-3.0), values.mana(250.0), values.mana(42.9)],
        [0, 100, 42]
    );
}

// spec H2-23.3: a bar sunk below the screen at size 120 or less draws DrawFullScreenInfo
// alone; above 120 the bar is drawn as ever, below the screen.
#[test]
fn a_sunk_bar_draws_the_full_screen_info() {
    let mut state = BarState::new();
    state.resize(120, 0);
    let spec = Spec {
        viewsize: 120,
        ..Spec::default()
    };
    let items = spec.draw(&mut state);
    let top = 480 + 23;
    assert_eq!(at(&items, "gfx/bmmana.lmp"), [(CENTRE + 3, top - 60)]);
    assert_eq!(at(&items, "gfx/gmmana.lmp"), [(CENTRE + 3, top - 42)]);
    assert_eq!(small_text(&items, top - 54), "000");
    assert_eq!(wad(&items)[0], pic("num_1", CENTRE + 38, top - 42));
    assert!(at(&items, "gfx/topbar1.lmp").is_empty());
    assert_eq!(state.chain(), 195.0, "the chain is placed at once");
    let mut state = BarState::new();
    state.resize(130, 0);
    let items = Spec {
        viewsize: 130,
        ..Spec::default()
    }
    .draw(&mut state);
    assert_eq!(at(&items, "gfx/topbar1.lmp"), [(CENTRE, top)]);
}

// spec H2-23.5: a raised bar draws DrawLowerBar: the class, its stats, the abilities its
// flags hold from strings.txt line 400 on, its portrait, armour, rings and puzzle pieces.
#[test]
fn a_raised_bar_draws_the_lower_bar() {
    let strings: Vec<Vec<u8>> = (0..406).map(|n| format!("line {n}").into_bytes()).collect();
    let pieces: Vec<Vec<u8>> = ["a", "", "b", "c", "d", "e"]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let spec = Spec {
        values: BarValues {
            flags: 8_388_608.0,
            strength: 7.0,
            experience: 1234.0,
            armor: Armor {
                helmet: 10.0,
                ..Armor::default()
            },
            rings: [0.0, 50.0, 0.0, 0.0],
            ..Spec::default().values
        },
        class: 3,
        strings: &strings,
        puzzle_pieces: &pieces,
        frametime: 10.0,
        ..Spec::default()
    };
    let mut state = BarState::new();
    state.command(BarCommand::ShowInfo, (0.0, 0), (100, KeyDest::Game));
    let items = spec.draw(&mut state);
    let top = 480 - 144;
    assert_eq!(at(&items, "gfx/btmbar1.lmp"), [(CENTRE, top + 46)]);
    assert_eq!(small_text(&items, top + 48), "Necromancer");
    assert_eq!(small_text(&items, top + 58), "int00str07");
    assert_eq!(small_text(&items, top + 70), "dex00exp001234");
    assert_eq!(
        small_text(&items, top + 89),
        "",
        "the first ability is not held"
    );
    assert_eq!(small_text(&items, top + 96), "line 405");
    assert_eq!(at(&items, "gfx/cport3.lmp"), [(CENTRE + 134, top + 50)]);
    assert_eq!(at(&items, "gfx/armor1.lmp"), [(CENTRE + 164, top + 115)]);
    assert_eq!(small_text(&items, top + 136), "+10");
    assert_eq!(at(&items, "gfx/ring_w.lmp"), [(CENTRE + 44, top + 119)]);
    assert_eq!(at(&items, "gfx/ringhlth.lmp"), [(CENTRE + 60, top + 142)]);
    assert_eq!(at(&items, "gfx/rhlthcvr.lmp"), [(CENTRE + 73, top + 142)]);
    assert_eq!(at(&items, "gfx/puzzle/a.lmp"), [(CENTRE + 194, top + 51)]);
    assert_eq!(at(&items, "gfx/puzzle/d.lmp"), [(CENTRE + 287, top + 51)]);
    assert_eq!(at(&items, "gfx/puzzle/e.lmp"), [(CENTRE + 194, top + 82)]);

    let mut state = BarState::new();
    state.command(BarCommand::ShowInfo, (0.0, 0), (100, KeyDest::Game));
    let items = Spec {
        class: 5,
        strings: &strings[..405],
        frametime: 10.0,
        ..Spec::default()
    }
    .draw(&mut state);
    assert_eq!(
        small_text(&items, top + 48),
        "Paladin",
        "the Demoness needs the pack"
    );
    assert_eq!(at(&items, "gfx/cport1.lmp").len(), 1);
    assert_eq!(
        small_text(&items, top + 96),
        "",
        "line 401 past the strings"
    );
}

// spec H2-23.2: rings in use go down the right edge, the artifacts in use along the top
// left of them, each animated at 16 frames a second.
#[test]
fn active_rings_and_artifacts_are_animated() {
    let spec = Spec {
        values: BarValues {
            rings_active: 9.0,
            artifact_active: 6.0,
            ..Spec::default().values
        },
        time: 0.5,
        ..Spec::default()
    };
    let items = spec.draw(&mut BarState::new());
    assert_eq!(at(&items, "gfx/rngtrn9.lmp"), [(590, 1)]);
    assert_eq!(at(&items, "gfx/rngfly9.lmp"), [(590, 34)]);
    assert_eq!(at(&items, "gfx/pwrbook9.lmp"), [(540, 1)]);
    assert_eq!(at(&items, "gfx/durshd9.lmp"), [(490, 1)]);
    let items = Spec {
        values: BarValues {
            artifact_active: 1.0,
            ..Spec::default().values
        },
        time: 1.0,
        ..Spec::default()
    }
    .draw(&mut BarState::new());
    assert_eq!(
        at(&items, "gfx/durhst1.lmp"),
        [(590, 1)],
        "16 frames wrap to 1"
    );
}

// spec H2-23.4: an open inventory draws up to six icons with their counts, the selected
// one marked, and closes past its hide time sending its selection.
#[test]
fn the_open_inventory_is_drawn_until_it_hides() {
    let mut counts = [0.0; INVENTORY_SLOTS];
    counts[3] = 1.0;
    counts[5] = 12.0;
    let mut state = BarState::new();
    state.inventory_changed(&counts);
    state.take_selection();
    state.command(BarCommand::InvRight, (0.0, 0), (100, KeyDest::Game));
    let spec = Spec {
        values: BarValues {
            counts,
            ..Spec::default().values
        },
        time: 1.0,
        ..Spec::default()
    };
    let items = spec.draw(&mut state);
    assert_eq!(at(&items, "gfx/artisel.lmp"), [(CENTRE + 73, TOP - 49)]);
    assert_eq!(
        at(&items, "gfx/arti03.lmp"),
        [(CENTRE + 64, TOP - 37), (CENTRE + 144, TOP + 3)],
        "the inventory's, then the bar's current item"
    );
    assert_eq!(at(&items, "gfx/arti05.lmp"), [(CENTRE + 97, TOP - 37)]);
    assert_eq!(at(&items, "gfx/artinum2.lmp"), [(CENTRE + 117, TOP - 16)]);
    assert_eq!(
        at(&items, "gfx/artinum1.lmp"),
        [
            (CENTRE + 84, TOP - 16),
            (CENTRE + 113, TOP - 16),
            (CENTRE + 164, TOP + 24)
        ]
    );
    assert_eq!(state.take_selection(), None);
    let items = Spec { time: 5.0, ..spec }.draw(&mut state);
    assert!(at(&items, "gfx/artisel.lmp").is_empty());
    assert_eq!(
        (state.open(), state.take_selection()),
        (Showing::Hidden, Some(4))
    );
}

fn score(name: &str, frags: i32) -> Score {
    Score {
        name: name.as_bytes().to_vec(),
        frags,
        colors: 0,
    }
}

/// The characters drawn, by place.
fn chars(items: &[Placed]) -> Vec<(i32, i32, u8)> {
    items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Char { x, y, ch } | HudItem::HighChar { x, y, ch } => Some((x, y, ch)),
            _ => None,
        })
        .collect()
}

// spec H2-23.6: +showdm in deathmatch draws title8 and each named player by frags from 62
// down while a row fits, the king's mark 12 left, the viewer's 8 left.
#[test]
fn the_deathmatch_overlay_lists_players() {
    let scores = [score("a", 5), score("bb", 12), score("", 40)];
    let spec = Spec {
        gametype: HUD_GAME_DEATHMATCH,
        scores: &scores,
        classes: &[1, 2, 0],
        king_of_hill: 1,
        ..Spec::default()
    };
    let mut state = BarState::new();
    state.command(BarCommand::ShowDm, (0.0, 0), (100, KeyDest::Game));
    let items = spec.draw(&mut state);
    assert!(items.iter().any(|p| p.anchor == Anchor::Centered
        && p.item
            == HudItem::Lmp {
                path: "gfx/menu/title8.lmp".to_owned(),
                x: LmpX::Centred,
                y: 0
            }));
    let x = 240;
    let drawn = chars(&items);
    assert_eq!(
        drawn.get(..6).unwrap_or_default(),
        [
            (x - 12, 61, KING_MARK),
            (x + 8, 61, b' '),
            (x + 16, 61, b'1'),
            (x + 24, 61, b'2'),
            (x + 64, 62, b'b'),
            (x + 72, 62, b'b'),
        ]
    );
    assert!(drawn.contains(&(x - 8, 71, VIEWER_MARK)));
    let fill = HudItem::Fill {
        x,
        y: 66,
        w: 40,
        h: 4,
        color: 0,
    };
    assert!(
        items.iter().any(|p| p.item == fill),
        "the trousers' fill below the shirt's"
    );
    let short = Spec {
        screen: [640, 75],
        ..spec
    }
    .draw(&mut state);
    assert!(
        !chars(&short).iter().any(|&(_, y, _)| y == 71),
        "a row must fit"
    );
}

// spec H2-23.6: with dm_mode 1 the small overlay lists up to eight players from 46 down, the
// viewer's frags in the font's second half; with 2 up to four above a bar at rest, and
// nothing over a moving bar; with 0 nothing.
#[test]
fn the_small_deathmatch_overlay_follows_dm_mode() {
    let scores: Vec<Score> = (0..10).map(|n| score("p", n)).collect();
    let spec = Spec {
        gametype: HUD_GAME_DEATHMATCH,
        scores: &scores,
        viewentity: 10,
        ..Spec::default()
    };
    let rows = |state: &mut BarState| {
        let items = spec.draw(state);
        items
            .iter()
            .filter_map(|p| match p.item {
                HudItem::Fill { y, w: 28, .. } => Some(y),
                _ => None,
            })
            .step_by(2)
            .collect::<Vec<_>>()
    };
    let mut state = BarState::new();
    assert_eq!(rows(&mut state), [46, 56, 66, 76, 86, 96, 106, 116]);
    let items = spec.draw(&mut state);
    assert!(items.iter().any(|p| p.item
        == HudItem::HighChar {
            x: 28,
            y: 45,
            ch: b'9'
        }));
    state.set_dm_setting(2.0);
    assert_eq!(rows(&mut state), [434, 444, 454, 464]);
    state.command(BarCommand::ShowInfo, (0.0, 0), (100, KeyDest::Game));
    assert_eq!(
        rows(&mut state).len(),
        4,
        "drawn before the bar moves this frame"
    );
    assert!(rows(&mut state).is_empty(), "the bar is moving");
    state.set_dm_setting(0.0);
    state.command(BarCommand::HideInfo, (0.0, 0), (100, KeyDest::Game));
    assert!(rows(&mut state).is_empty());
}

// spec H2-23.7: +showdm out of deathmatch shows the pieces held, four down the left with
// their names after them, the rest down the right with their names below, ending at it.
#[test]
fn the_puzzle_overlay_names_the_pieces() {
    let puzzles = PuzzleNames::parse(b"1\nkey Ancient Key\n");
    let pieces: Vec<Vec<u8>> = ["key", "x", "", "a", "b", "c"]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
    let spec = Spec {
        puzzle_pieces: &pieces,
        puzzles: Some(&puzzles),
        ..Spec::default()
    };
    let mut state = BarState::new();
    state.command(BarCommand::ShowDm, (0.0, 0), (100, KeyDest::Game));
    let items = spec.draw(&mut state);
    let centred: Vec<_> = items
        .iter()
        .filter(|p| p.anchor == Anchor::Centered)
        .map(|p| &p.item)
        .collect();
    let lmp = |path: &str, x, y| HudItem::Lmp {
        path: path.to_owned(),
        x: LmpX::At(x),
        y,
    };
    assert!(centred.contains(&&lmp("gfx/puzzle/key.lmp", 10, 40)));
    assert!(centred.contains(&&HudItem::Char {
        x: 45,
        y: 40,
        ch: b'A'
    }));
    assert!(
        centred.contains(&&HudItem::Char {
            x: 45,
            y: 72,
            ch: b'U'
        }),
        "Unknown"
    );
    assert!(centred.contains(&&lmp("gfx/puzzle/c.lmp", 278, 40)));
    assert!(centred.contains(&&HudItem::Char {
        x: 219,
        y: 58,
        ch: b'U'
    }));
}

// spec H2-23.2: the pictures the host loads are every one the bar may draw.
#[test]
fn the_pictures_cover_the_bar() {
    let puzzles = PuzzleNames::parse(b"1\nkey Ancient Key\n");
    let pictures = Hexen2Bar::pictures(&puzzles);
    assert_eq!(pictures.len(), 32 + 3 + 6 * 16 + 15 + 10 + 1);
    for name in [
        "gfx/cport5.lmp",
        "gfx/rngtrn16.lmp",
        "gfx/durshd1.lmp",
        "gfx/arti14.lmp",
        "gfx/artinum9.lmp",
        "gfx/puzzle/key.lmp",
        "gfx/menu/title8.lmp",
    ] {
        assert!(pictures.iter().any(|p| p == name), "{name}");
    }
}
