// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::string_slice,
    reason = "test code: a failed index is a failed test; the numbers are the spec's, small, \
              and the text ASCII"
)]

use super::{
    Autocam, BarPlayer, Board, HudSwap, PingRequest, QuakeWorldBar, Rows, STAT_ITEMS, Sbar,
    color_for_map,
};
use crate::client::{PlayerNum, Role, Scores, stat};
use crate::hud::{Anchor, HudItem, LmpX, Placed};

/// What a QuakeWorld bar is drawn from: the ordinary case is id's defaults, a player alone in
/// slot 0 at full health on a 640 by 480 layer, heads-up at a view size of 100, no teams.
struct Frame {
    stats: [i32; 32],
    gettime: [f32; 32],
    time: f32,
    realtime: f64,
    players: Vec<BarPlayer>,
    playernum: PlayerNum,
    role: Role,
    autocam: Autocam,
    teamplay: i32,
    intermission: i32,
    completed_time: i32,
    showscores: Scores,
    showteamscores: Scores,
    lines: i32,
    sbar: Sbar,
    hudswap: HudSwap,
    screen: [i32; 2],
}

impl Default for Frame {
    fn default() -> Self {
        let mut stats = [0; 32];
        stats[stat::HEALTH] = 100;
        Self {
            stats,
            gettime: [0.0; 32],
            time: 100.0,
            realtime: 100.0,
            players: vec![player(b"me", 0)],
            playernum: PlayerNum::new(0),
            role: Role::Player,
            autocam: Autocam::Free,
            teamplay: 0,
            intermission: 0,
            completed_time: 0,
            showscores: Scores::Hidden,
            showteamscores: Scores::Hidden,
            lines: 48,
            sbar: Sbar::HeadsUp,
            hudswap: HudSwap::Right,
            screen: [640, 480],
        }
    }
}

/// A player of `name` with `frags`, colours 0, ping 50, no loss, in the game since 0.
fn player(name: &[u8], frags: i32) -> BarPlayer {
    BarPlayer {
        name: name.to_vec(),
        frags,
        colors: [0, 0],
        ping: 50,
        pl: 0,
        entertime: 0.0,
        role: Role::Player,
        team: Vec::new(),
    }
}

impl Frame {
    fn bar(&self) -> QuakeWorldBar<'_> {
        QuakeWorldBar {
            time: self.time,
            realtime: self.realtime,
            stats: &self.stats,
            item_gettime: &self.gettime,
            faceanimtime: 0.0,
            players: &self.players,
            playernum: self.playernum,
            role: self.role,
            autocam: self.autocam,
            teamplay: self.teamplay,
            intermission: self.intermission,
            completed_time: self.completed_time,
            showscores: self.showscores,
            showteamscores: self.showteamscores,
            lines: self.lines,
            sbar: self.sbar,
            hudswap: self.hudswap,
            screen: self.screen,
        }
    }

    /// `Sbar_Draw` with a fresh board.
    fn draw(&self) -> Vec<Placed> {
        self.bar().status_bar(&mut Board::default())
    }
}

/// The pictures, `(name, x, y)`.
fn pics(items: &[Placed]) -> Vec<(String, i32, i32)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Pic { name, x, y } => Some((name.clone(), *x, *y)),
            _ => None,
        })
        .collect()
}

/// The sub-pictures, `(name, x, y, src)`.
fn sub_pics(items: &[Placed]) -> Vec<(String, i32, i32, [i32; 4])> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::SubPic { name, x, y, src } => Some((name.clone(), *x, *y, *src)),
            _ => None,
        })
        .collect()
}

/// The text of the characters drawn on row `y`, by x.
fn row(items: &[Placed], y: i32) -> Vec<(i32, u8)> {
    let mut chars: Vec<(i32, u8)> = items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Char { x, y: at, ch } if at == y => Some((x, ch)),
            _ => None,
        })
        .collect();
    chars.sort_unstable();
    chars
}

/// The characters on row `y` from `x` as text, a gap of a column a space.
fn text_at(items: &[Placed], x: i32, y: i32) -> String {
    let mut out = String::new();
    let mut next = x;
    for (cx, ch) in row(items, y) {
        if cx < x {
            continue;
        }
        while next < cx {
            out.push(' ');
            next += 8;
        }
        out.push(char::from(ch));
        next = cx + 8;
    }
    out
}

/// Whether each character of `text` is drawn at `x` and on, a column apart, on row `y`.
fn has_text(items: &[Placed], x: i32, y: i32, text: &[u8]) -> bool {
    text.iter().zip((x..).step_by(8)).all(|(&ch, at)| {
        items
            .iter()
            .any(|p| p.item == HudItem::Char { x: at, y, ch })
    })
}

/// The fills, `(x, y, w, h, color)`.
fn fills(items: &[Placed]) -> Vec<(i32, i32, i32, i32, i32)> {
    items
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Fill { x, y, w, h, color } => Some((x, y, w, h, color)),
            _ => None,
        })
        .collect()
}

// spec QW-16.1: the bar is heads-up with cl_sbar 0 at a view size of 100 or more, solid
// otherwise; cl_hudswap is truncated as a qboolean
#[test]
fn cl_sbar_and_the_view_size_choose_the_layout() {
    assert_eq!(Sbar::of(0.0, 100.0), Sbar::HeadsUp);
    assert_eq!(Sbar::of(0.0, 120.0), Sbar::HeadsUp);
    assert_eq!(Sbar::of(0.0, 90.0), Sbar::Solid);
    assert_eq!(Sbar::of(1.0, 100.0), Sbar::Solid);
    assert_eq!(Sbar::of(0.5, 100.0), Sbar::Solid);
    assert_eq!(HudSwap::of(0.0), HudSwap::Right);
    assert_eq!(HudSwap::of(0.5), HudSwap::Right);
    assert_eq!(HudSwap::of(1.0), HudSwap::Left);
    assert_eq!(HudSwap::of(-1.0), HudSwap::Left);
}

// spec QW-16.1: the bar's pieces are placed on the layer from its left, not centred, and every
// piece is the screen's
#[test]
fn the_bar_is_drawn_from_the_layers_left() {
    let frame = Frame {
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    let items = frame.draw();
    assert!(items.iter().all(|p| p.anchor == Anchor::Screen));
    let found = pics(&items);
    assert!(found.contains(&("sbar".to_owned(), 0, 456)));
    assert!(found.contains(&("ibar".to_owned(), 0, 432)));
    assert!(found.contains(&("face1".to_owned(), 112, 456)));
}

// spec QW-16.1: a solid bar on a layer wider than 320 clears the rest of its rows with the
// backtile, after the overlays and before the small scoreboard; a heads-up one does not
#[test]
fn a_solid_bar_clears_right_of_itself() {
    let frame = Frame {
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    let items = frame.draw();
    let tile = items.iter().position(|p| {
        p.item
            == HudItem::TileClear {
                x: 320,
                y: 432,
                w: 320,
                h: 48,
            }
    });
    let mini = items
        .iter()
        .position(|p| matches!(p.item, HudItem::Fill { x: 324, .. }));
    assert!(tile.is_some());
    assert!(tile < mini, "{tile:?} {mini:?}");
    let heads_up = Frame::default().draw();
    assert!(
        !heads_up
            .iter()
            .any(|p| matches!(p.item, HudItem::TileClear { .. }))
    );
    let narrow = Frame {
        sbar: Sbar::Solid,
        screen: [320, 200],
        ..Frame::default()
    };
    assert!(
        !narrow
            .draw()
            .iter()
            .any(|p| matches!(p.item, HudItem::TileClear { .. }))
    );
}

// spec QW-16.1: no inventory or frag list with 24 lines or fewer, and nothing of the bar with
// none
#[test]
fn the_lines_choose_the_parts() {
    let short = Frame {
        lines: 24,
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    let found = pics(&short.draw());
    assert!(found.iter().any(|(name, ..)| name == "sbar"));
    assert!(!found.iter().any(|(name, ..)| name == "ibar"));
    let none = Frame {
        lines: 0,
        ..Frame::default()
    };
    assert!(none.draw().is_empty());
}

// spec QW-16.2: the main area draws the bar's picture only when solid, then the numbers and the
// face from STAT_ITEMS
#[test]
fn the_main_area_reads_stat_items() {
    let mut frame = Frame::default();
    frame.stats[STAT_ITEMS] = 0x0000_2000 | 0x0000_0100;
    frame.stats[stat::ARMOR] = 20;
    frame.stats[stat::AMMO] = 30;
    frame.stats[stat::HEALTH] = 45;
    let found = pics(&frame.draw());
    assert!(!found.iter().any(|(name, ..)| name == "sbar"));
    for expected in [
        ("sb_armor1", 0, 456),
        ("anum_2", 48, 456),
        ("anum_0", 72, 456),
        ("face3", 112, 456),
        ("num_4", 160, 456),
        ("num_5", 184, 456),
        ("sb_shells", 224, 456),
        ("num_3", 272, 456),
    ] {
        assert!(
            found.contains(&(expected.0.to_owned(), expected.1, expected.2)),
            "{expected:?} in {found:?}"
        );
    }
}

// spec QW-16.3: heads-up, each weapon is its picture's top 24 by 16 down the right edge, the
// shotgun only above a height of 200; hudswap moves them to the left
#[test]
fn heads_up_weapons_run_down_an_edge() {
    let mut frame = Frame::default();
    frame.stats[STAT_ITEMS] = 0x1 | 0x2 | 0x40;
    frame.stats[stat::ACTIVEWEAPON] = 0x2;
    frame.gettime[6] = 99.95;
    let found = sub_pics(&frame.draw());
    assert!(found.contains(&(
        "inv_shotgun".to_owned(),
        616,
        456 - 68 - 7 * 16,
        [0, 0, 24, 16]
    )));
    assert!(found.contains(&(
        "inv2_sshotgun".to_owned(),
        616,
        456 - 68 - 6 * 16,
        [0, 0, 24, 16]
    )));
    // 0.05 seconds since it was picked up: frame 0, `(0 % 5) + 2`.
    assert!(found.contains(&(
        "inva1_lightng".to_owned(),
        616,
        456 - 68 - 16,
        [0, 0, 24, 16]
    )));
    frame.screen = [640, 200];
    frame.hudswap = HudSwap::Left;
    let found = sub_pics(&frame.draw());
    assert!(!found.iter().any(|(name, ..)| name == "inv_shotgun"));
    assert!(found.contains(&(
        "inv2_sshotgun".to_owned(),
        0,
        176 - 68 - 6 * 16,
        [0, 0, 24, 16]
    )));
}

// spec QW-16.3: a weapon picked up after the client's time flashes from the first frame
#[test]
fn a_flash_before_its_time_starts_at_the_first_frame() {
    let mut frame = Frame {
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    frame.stats[STAT_ITEMS] = 0x1;
    frame.gettime[0] = 100.5;
    assert!(pics(&frame.draw()).contains(&("inva1_shotgun".to_owned(), 0, 440)));
}

// spec QW-16.3: heads-up, each ammo count is a part of ibar at the edge with its digits on it
#[test]
fn heads_up_ammo_is_cut_from_ibar() {
    let mut frame = Frame::default();
    frame.stats[stat::SHELLS] = 25;
    frame.stats[stat::CELLS] = 100;
    let items = frame.draw();
    let found = sub_pics(&items);
    assert!(found.contains(&("ibar".to_owned(), 598, 456 - 24 - 4 * 11, [3, 0, 42, 11])));
    assert!(found.contains(&("ibar".to_owned(), 598, 456 - 24 - 11, [147, 0, 42, 11])));
    assert_eq!(
        row(&items, 456 - 24 - 4 * 11),
        [(640 - 31 + 4, 18 + 2), (640 - 23 + 4, 18 + 5)]
    );
    assert_eq!(
        row(&items, 456 - 24 - 11),
        [(605, 19), (613, 18), (621, 18)]
    );
    frame.hudswap = HudSwap::Left;
    let items = frame.draw();
    assert!(sub_pics(&items).contains(&("ibar".to_owned(), 0, 456 - 24 - 11, [147, 0, 42, 11])));
    assert_eq!(row(&items, 456 - 24 - 11), [(7, 19), (15, 18), (23, 18)]);
}

// spec QW-16.3: solid, the counts are Quake's, and the items and sigils are drawn whatever their
// time
#[test]
fn solid_inventory_counts_and_items() {
    let mut frame = Frame {
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    frame.stats[stat::SHELLS] = 7;
    frame.stats[STAT_ITEMS] = (1 << 17) | (1 << 28);
    frame.gettime[17] = 99.9;
    let items = frame.draw();
    // `(6*i+3)*8 - 2` and `Sbar_DrawCharacter`'s 4.
    assert_eq!(row(&items, 432)[0], (26, 18 + 7));
    let found = pics(&items);
    assert!(found.contains(&("sb_key1".to_owned(), 192, 440)));
    assert!(found.contains(&("sb_sigil1".to_owned(), 288, 440)));
}

// spec QW-16.4: the solo scoreboard prints the time alone, for the scores held or no health
#[test]
fn the_solo_scoreboard_prints_the_time() {
    let mut frame = Frame {
        time: 125.0,
        ..Frame::default()
    };
    frame.stats[stat::HEALTH] = 0;
    let items = frame.draw();
    assert!(pics(&items).contains(&("scorebar".to_owned(), 0, 456)));
    assert_eq!(text_at(&items, 184, 460), "Time :  2:05");
    assert!(
        !pics(&items)
            .iter()
            .any(|(name, ..)| name.starts_with("face"))
    );
}

// spec QW-16.4: a spectator sees the spectator's lines and no inventory, or tracking someone the
// bar and whom it tracks
#[test]
fn a_spectator_sees_its_mode() {
    let mut frame = Frame {
        role: Role::Spectator,
        ..Frame::default()
    };
    frame.stats[STAT_ITEMS] = 0x1;
    let items = frame.draw();
    assert_eq!(text_at(&items, 104, 460), "SPECTATOR MODE");
    assert_eq!(text_at(&items, 52, 468), "Press [ATTACK] for AutoCamera");
    assert!(sub_pics(&items).is_empty());
    frame.players.push(player(b"a_very_long_name", 3));
    frame.autocam = Autocam::Track(1);
    let items = frame.draw();
    assert_eq!(
        text_at(&items, 0, 448),
        "Tracking a_very_long_n, [JUMP] for next"
    );
    assert!(!sub_pics(&items).is_empty());
    assert!(pics(&items).iter().any(|(name, ..)| name == "face1"));
}

// spec QW-16.5: Sbar_ColorForMap holds the row to 0 to 13 and takes its sixteen colours plus 8
#[test]
fn colours_are_held_to_the_rows() {
    assert_eq!(color_for_map(0), 8);
    assert_eq!(color_for_map(4), 72);
    assert_eq!(color_for_map(13), 216);
    assert_eq!(color_for_map(14), 216);
    assert_eq!(color_for_map(-3), 8);
}

// spec QW-16.5: the frag list draws the top four players, no spectator, beside the bar when
// solid or narrow, the frags the first three characters of %3i
#[test]
fn the_frag_list_draws_the_top_four() {
    let mut frame = Frame {
        sbar: Sbar::Solid,
        ..Frame::default()
    };
    frame.players = vec![
        player(b"me", 1),
        player(b"b", -1000),
        player(b"c", 9),
        BarPlayer {
            role: Role::Spectator,
            ..player(b"spec", 50)
        },
    ];
    frame.players[2].colors = [4, 14];
    let items = frame.draw();
    let blocks: Vec<_> = fills(&items)
        .into_iter()
        .filter(|f| f.1 == 433 || f.1 == 437)
        .collect();
    assert_eq!(
        blocks,
        [
            (194, 433, 28, 4, 72),
            (194, 437, 28, 3, 216),
            (226, 433, 28, 4, 8),
            (226, 437, 28, 3, 8),
            (258, 433, 28, 4, 8),
            (258, 437, 28, 3, 8),
        ]
    );
    assert_eq!(
        row(&items, 432)
            .into_iter()
            .filter(|c| c.0 >= 196)
            .collect::<Vec<_>>(),
        [
            (196, b' '),
            (204, b' '),
            (212, b'9'),
            (222, 16),
            (228, b' '),
            (236, b' '),
            (244, b'1'),
            (248, 17),
            (260, b'-'),
            (268, b'1'),
            (276, b'0'),
        ]
    );
    assert!(
        Frame::default()
            .draw()
            .iter()
            .all(|p| !matches!(p.item, HudItem::Fill { y: 433, .. }))
    );
    let narrow = Frame {
        screen: [320, 240],
        ..Frame::default()
    };
    assert!(fills(&narrow.draw()).iter().any(|f| f.1 == 240 - 24 - 23));
}

/// A frame of three players, `me` second by frags, with pings, loss and a spectator.
fn table() -> Frame {
    let mut frame = Frame {
        showscores: Scores::Shown,
        realtime: 400.0,
        ..Frame::default()
    };
    frame.players = vec![
        BarPlayer {
            pl: 30,
            ping: 1200,
            entertime: 100.0,
            team: b"blue_team_long_x".to_vec(),
            ..player(b"me", 5)
        },
        BarPlayer {
            ping: 30,
            team: b"red".to_vec(),
            ..player(b"them", 12)
        },
        BarPlayer {
            role: Role::Spectator,
            ..player(b"spec", 40)
        },
    ];
    frame
}

// spec QW-16.6: the deathmatch overlay lists every player with ping, loss, minutes, colours,
// frags and name, the spectators last, the title centred on 160
#[test]
fn the_deathmatch_overlay_lists_pings_and_times() {
    let items = table().draw();
    assert!(items.iter().any(|p| p.item
        == HudItem::Lmp {
            path: "gfx/ranking.lmp".to_owned(),
            x: LmpX::Around(160),
            y: 0
        }));
    assert_eq!(text_at(&items, 16, 24), "ping pl time frags name");
    assert_eq!(text_at(&items, 16, 40), "  30  0    6   12  them");
    // Rows ten apart; the ping held to 999 and a loss above 25 in the high characters.
    assert_eq!(&text_at(&items, 16, 50)[..4], " 999");
    assert_eq!(row(&items, 50).iter().filter(|c| c.1 >= 0x80).count(), 3);
    assert_eq!(text_at(&items, 80, 50), "   5 \u{10}  5\u{11} me");
    // The spectator's loss and its word overlap, as id draws them.
    assert!(has_text(&items, 48, 60, b"  0"));
    assert!(has_text(&items, 56, 60, b"(spectator)"));
    assert!(has_text(&items, 168, 60, b"spec"));
    assert!(fills(&items).contains(&(120, 40, 40, 4, 8)));
}

// spec QW-16.6: with teamplay the overlay starts at 4 with the team's first four characters
// before the name; in an intermission the time is the completed time's
#[test]
fn the_deathmatch_overlay_with_teams() {
    let mut frame = table();
    frame.teamplay = 1;
    frame.showteamscores = Scores::Hidden;
    frame.intermission = 1;
    frame.completed_time = 220;
    let items = frame.draw();
    assert_eq!(text_at(&items, 4, 24), "ping pl time frags team name");
    assert_eq!(text_at(&items, 156, 50), "blue me");
    assert_eq!(&text_at(&items, 68, 50)[..4], "   2");
}

// spec QW-16.7: the overlay asks for the pings every two seconds, and rows that ran over the
// screen squish the next frames' to 8
#[test]
fn the_overlay_asks_for_pings_and_squishes() {
    let frame = table();
    let mut board = Board::default();
    drop(frame.bar().status_bar(&mut board));
    assert_eq!(board.pings, PingRequest::Due);
    assert_eq!(board.take_pings(), Some(&b"pings"[..]));
    assert_eq!(board.last_ping_request, 400.0);
    drop(frame.bar().status_bar(&mut board));
    assert_eq!(board.take_pings(), None);
    let later = Frame {
        realtime: 402.5,
        ..table()
    };
    drop(later.bar().status_bar(&mut board));
    assert_eq!(board.take_pings(), Some(&b"pings"[..]));
    assert_eq!(board.rows, Rows::Spaced);
    let short = Frame {
        screen: [640, 58],
        lines: 0,
        ..table()
    };
    drop(short.bar().status_bar(&mut board));
    assert_eq!(board.rows, Rows::Squished);
    let items = table().bar().status_bar(&mut board);
    assert_eq!(&text_at(&items, 16, 48)[..4], " 999");
    assert!(has_text(&items, 56, 56, b"(spectator)"));
    assert!(fills(&items).contains(&(120, 41, 40, 3, 8)));
    assert_eq!(board.cleared().rows, Rows::Squished);
    assert_eq!(board.cleared().last_ping_request, 0.0);
}

// spec QW-16.8: the team overlay sums each team's frags and players and its pings, sorted by
// frags, the viewer's team marked, then the deathmatch overlay below
#[test]
fn the_team_overlay_lists_the_teams() {
    let mut frame = table();
    frame.showscores = Scores::Hidden;
    frame.showteamscores = Scores::Shown;
    frame.teamplay = 2;
    frame.players.push(BarPlayer {
        ping: 90,
        team: b"blue_team_long_xyz".to_vec(),
        ..player(b"ally", 1)
    });
    let items = frame.draw();
    assert_eq!(text_at(&items, 36, 24), "low/avg/high team total players");
    assert_eq!(text_at(&items, 36, 40), " 30/ 30/ 30  red     12     1");
    assert_eq!(
        text_at(&items, 36, 48),
        " 90/645/999 \u{10}blue\u{11}    6     2"
    );
    assert_eq!(text_at(&items, 4, 64), "ping pl time frags team name");
    frame.teamplay = 0;
    let items = frame.draw();
    assert_eq!(text_at(&items, 16, 24), "ping pl time frags name");
}

// spec QW-16.8: a dead player sees the team overlay in a team game unless the scores are held
#[test]
fn a_dead_player_sees_the_team_scores() {
    let mut frame = table();
    frame.showscores = Scores::Hidden;
    frame.teamplay = 1;
    frame.stats[stat::HEALTH] = 0;
    assert_eq!(
        text_at(&frame.draw(), 36, 24),
        "low/avg/high team total players"
    );
    frame.showscores = Scores::Shown;
    assert_eq!(
        text_at(&frame.draw(), 4, 24),
        "ping pl time frags team name"
    );
}

// spec QW-16.9: the small scoreboard lists the players around the viewer at 324 on a layer of
// 512 or wider, and from 640 in a team game the teams past a separator
#[test]
fn the_small_scoreboard_sits_beside_the_bar() {
    let mut frame = Frame {
        players: (0..10_u8)
            .map(|i| player(&[b'a' + i], 100 - i32::from(i)))
            .collect(),
        playernum: PlayerNum::new(8),
        ..Frame::default()
    };
    let items = frame.draw();
    // Six rows from 431, the viewer's place 8 less three is 5, held to 10 - 6 = 4.
    let names: Vec<u8> = (0..6)
        .map(|n| row(&items, 431 + 8 * n).last().unwrap_or(&(0, b'?')).1)
        .collect();
    assert_eq!(names, b"efghij");
    assert_eq!(text_at(&items, 324, 431 + 32), "\u{10} 92\u{11} i");
    frame.lines = 16;
    assert!(fills(&frame.draw()).is_empty());
    frame.lines = 48;
    frame.screen = [511, 480];
    assert!(!fills(&frame.draw()).iter().any(|f| f.0 == 324));
    let mut teams = Frame {
        teamplay: 1,
        ..Frame::default()
    };
    teams.players[0].team = b"red".to_vec();
    let items = teams.draw();
    assert_eq!(text_at(&items, 324, 431), "\u{10}  0\u{11} red  me");
    assert_eq!(row(&items, 432).iter().filter(|c| c.1 == 14).count(), 1);
    assert_eq!(text_at(&items, 540, 432), "\u{10}red \u{11}    0");
}

// spec QW-16.10: the intermission's overlay is the team scores in a team game unless the scores
// are held, and the finale's picture is centred at 16
#[test]
fn the_intermission_and_finale_overlays() {
    let mut frame = table();
    frame.showscores = Scores::Hidden;
    frame.teamplay = 1;
    let items = frame.bar().intermission_overlay(&mut Board::default());
    assert_eq!(text_at(&items, 36, 24), "low/avg/high team total players");
    frame.showscores = Scores::Shown;
    let items = frame.bar().intermission_overlay(&mut Board::default());
    assert_eq!(text_at(&items, 4, 24), "ping pl time frags team name");
    assert_eq!(
        QuakeWorldBar::finale_overlay()[0].item,
        HudItem::Lmp {
            path: "gfx/finale.lmp".to_owned(),
            x: LmpX::Centred,
            y: 16
        }
    );
}
