// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a failed index is a failed test; the numbers are the spec's"
)]

use super::{Anchor, CenterMode, CenterPrint, HudInput, HudItem, Layout, Placed};
use crate::client::{MissionPack, MissionPacks, Score, Scores, stat};

/// What a status bar is drawn from: the ordinary case is a player at full health on a
/// single-player standard game, holding nothing.
struct Bar {
    game: MissionPacks,
    items: i32,
    stats: [i32; 32],
    gettime: [f32; 32],
    maxclients: usize,
    teamplay: f32,
    scores: Vec<Score>,
}

impl Default for Bar {
    fn default() -> Self {
        let mut stats = [0; 32];
        stats[stat::HEALTH] = 100;
        Self {
            game: MissionPacks::Standard,
            items: 0,
            stats,
            gettime: [0.0; 32],
            maxclients: 1,
            teamplay: 0.0,
            scores: vec![Score {
                name: b"me".to_vec(),
                frags: 0,
                colors: 0,
            }],
        }
    }
}

impl Bar {
    /// The bar with the inventory, at a time 10 seconds in.
    fn draw(&self) -> Vec<Placed> {
        self.input().status_bar(200)
    }

    /// What the bar reads, at a time 10 seconds in (AGPLAY-2.4).
    fn reading(&self) -> super::BarReading {
        self.input().reading()
    }

    fn input(&self) -> HudInput<'_> {
        HudInput {
            time: 10.0,
            items: self.items,
            item_gettime: &self.gettime,
            stats: &self.stats,
            faceanimtime: 0.0,
            maxclients: self.maxclients,
            gametype: 0,
            scores: &self.scores,
            viewentity: 1,
            levelname: b"start",
            intermission: 0,
            completed_time: 0.0,
            showscores: Scores::Hidden,
            lines: 48,
            game: self.game,
            teamplay: self.teamplay,
        }
    }

    fn pics(&self) -> Vec<(String, i32, i32)> {
        self.draw()
            .into_iter()
            .filter_map(|p| match p.item {
                HudItem::Pic { name, x, y } | HudItem::BarBack { name, x, y } => Some((name, x, y)),
                HudItem::Lmp { .. }
                | HudItem::Picture { .. }
                | HudItem::Char { .. }
                | HudItem::HighChar { .. }
                | HudItem::SmallChar { .. }
                | HudItem::ConsoleBack { .. }
                | HudItem::Fade(_)
                | HudItem::SubPic { .. }
                | HudItem::TileClear { .. }
                | HudItem::NetGraph { .. }
                | HudItem::Backdrop { .. }
                | HudItem::BigChar { .. }
                | HudItem::Lowered { .. }
                | HudItem::Fill { .. } => None,
            })
            .collect()
    }

    fn chars(&self) -> Vec<(i32, i32, u8)> {
        self.draw()
            .into_iter()
            .filter_map(|p| match p.item {
                HudItem::Char { x, y, ch } => Some((x, y, ch)),
                HudItem::HighChar { .. } | HudItem::SmallChar { .. } => None,
                HudItem::Pic { .. }
                | HudItem::BarBack { .. }
                | HudItem::Lmp { .. }
                | HudItem::Picture { .. }
                | HudItem::ConsoleBack { .. }
                | HudItem::Fade(_)
                | HudItem::SubPic { .. }
                | HudItem::TileClear { .. }
                | HudItem::NetGraph { .. }
                | HudItem::Backdrop { .. }
                | HudItem::BigChar { .. }
                | HudItem::Lowered { .. }
                | HudItem::Fill { .. } => None,
            })
            .collect()
    }

    fn fills(&self) -> Vec<(i32, i32, i32, i32, i32)> {
        self.draw()
            .into_iter()
            .filter(|p| p.anchor == Anchor::Bar)
            .filter(|p| matches!(p.item, HudItem::Fill { y, .. } if y >= 0))
            .filter_map(|p| match p.item {
                HudItem::Fill { x, y, w, h, color } => Some((x, y, w, h, color)),
                HudItem::Pic { .. }
                | HudItem::BarBack { .. }
                | HudItem::Lmp { .. }
                | HudItem::Picture { .. }
                | HudItem::Char { .. }
                | HudItem::HighChar { .. }
                | HudItem::SmallChar { .. }
                | HudItem::ConsoleBack { .. }
                | HudItem::SubPic { .. }
                | HudItem::TileClear { .. }
                | HudItem::NetGraph { .. }
                | HudItem::Backdrop { .. }
                | HudItem::BigChar { .. }
                | HudItem::Lowered { .. }
                | HudItem::Fade(_) => None,
            })
            .collect()
    }
}

fn has(pics: &[(String, i32, i32)], name: &str, x: i32, y: i32) -> bool {
    pics.contains(&(name.to_owned(), x, y))
}

fn named(pics: &[(String, i32, i32)], name: &str) -> bool {
    pics.iter().any(|(n, _, _)| n == name)
}

const KEY1: i32 = 1 << 17;
const KEY2: i32 = 1 << 18;
const INVISIBILITY: i32 = 1 << 19;
const GRENADE_LAUNCHER: i32 = 1 << 4;
const PROXIMITY_GUN: i32 = 1 << 16;
const LASER_CANNON: i32 = 1 << 23;
const MJOLNIR: i32 = 1 << 7;

// spec HUD-4.1: Hipnotic draws its keys on the bar at (209, 3) and (209, 12) and not in the
// inventory, whose other items stay where they were
#[test]
fn hipnotic_draws_its_keys_on_the_bar() {
    let bar = Bar {
        game: MissionPacks::Hipnotic,
        items: KEY1 | KEY2 | INVISIBILITY,
        ..Bar::default()
    };
    let p = bar.pics();
    assert!(has(&p, "sb_key1", 209, 3), "{p:?}");
    assert!(has(&p, "sb_key2", 209, 12));
    assert!(!has(&p, "sb_key1", 192, -16) && !has(&p, "sb_key2", 208, -16));
    assert!(has(&p, "sb_invis", 224, -16));
    let standard = Bar {
        items: KEY1 | KEY2,
        ..Bar::default()
    };
    let p = standard.pics();
    assert!(has(&p, "sb_key1", 192, -16) && has(&p, "sb_key2", 208, -16));
    assert!(!has(&p, "sb_key1", 209, 3) && !has(&p, "sb_key2", 209, 12));
    let one = Bar {
        game: MissionPacks::HipnoticRogue,
        items: KEY2,
        ..Bar::default()
    };
    let p = one.pics();
    assert!(
        has(&p, "sb_key2", 209, 12) && !named(&p, "sb_key1"),
        "{p:?}"
    );
}

// spec HUD-4.2: the laser cannon and Mjolnir from x 176, 24 apart, each flashing by its own
// bit's pickup time and drawn as the active weapon when it is
#[test]
fn hipnotic_draws_the_laser_cannon_and_mjolnir() {
    let mut bar = Bar {
        game: MissionPacks::Hipnotic,
        items: LASER_CANNON | MJOLNIR,
        ..Bar::default()
    };
    bar.stats[stat::ACTIVEWEAPON] = MJOLNIR;
    bar.gettime[23] = 9.75;
    let p = bar.pics();
    assert!(has(&p, "inva3_laser", 176, -16), "(2 % 5) + 2: {p:?}");
    assert!(has(&p, "inv2_mjolnir", 200, -16));
    let standard = Bar {
        items: LASER_CANNON | MJOLNIR,
        ..Bar::default()
    };
    assert!(!standard.pics().iter().any(|(n, _, _)| n.contains("laser")));
}

// spec HUD-4.3: the proximity gun shares the grenade launcher's slot at x 96
#[test]
fn hipnotic_proximity_gun_shares_the_grenade_slot() {
    let held = |items: i32, active: i32, gettime: &[(usize, f32)]| {
        let mut bar = Bar {
            game: MissionPacks::Hipnotic,
            items,
            ..Bar::default()
        };
        bar.stats[stat::ACTIVEWEAPON] = active;
        for &(bit, time) in gettime {
            bar.gettime[bit] = time;
        }
        bar.pics()
            .into_iter()
            .filter(|(_, x, y)| (*x, *y) == (96, -16))
            .map(|(n, _, _)| n)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        held(GRENADE_LAUNCHER | PROXIMITY_GUN, 0, &[]),
        ["inv_rlaunch", "inv_prox_gren"],
        "both held, neither active: the combined picture over the launcher"
    );
    assert_eq!(
        held(GRENADE_LAUNCHER | PROXIMITY_GUN, PROXIMITY_GUN, &[]),
        ["inv_rlaunch", "inv2_prox_gren"],
        "the proximity gun active"
    );
    assert_eq!(
        held(GRENADE_LAUNCHER | PROXIMITY_GUN, GRENADE_LAUNCHER, &[]),
        ["inv2_rlaunch", "inv2_gren_prox"],
        "the launcher active: its flash, and the proximity gun drawn over it no more"
    );
    assert_eq!(
        held(GRENADE_LAUNCHER | PROXIMITY_GUN, 0, &[(16, 10.0)]),
        ["inv_rlaunch", "inva1_prox_gren"],
        "the proximity gun just taken flashes"
    );
    assert_eq!(
        held(PROXIMITY_GUN, 0, &[]),
        ["inv_prox"],
        "the proximity gun alone"
    );
    assert_eq!(
        held(PROXIMITY_GUN, PROXIMITY_GUN, &[(16, 9.75)]),
        ["inva3_prox"],
        "alone and flashing: (2 % 5) + 2"
    );
    assert_eq!(
        held(GRENADE_LAUNCHER, 0, &[]),
        ["inv_rlaunch"],
        "the launcher alone keeps its own picture"
    );
}

// spec HUD-4.4: Hipnotic's wetsuit and empathy shields, bits 24 and 25, at x 288 and 304, with
// the sigils still drawn
#[test]
fn hipnotic_draws_its_items_and_the_sigils() {
    let bar = Bar {
        game: MissionPacks::Hipnotic,
        items: (1 << 24) | (1 << 25) | (1 << 28),
        ..Bar::default()
    };
    let p = bar.pics();
    assert!(has(&p, "sb_wsuit", 288, -16), "{p:?}");
    assert!(has(&p, "sb_eshld", 304, -16));
    assert!(has(&p, "sb_sigil1", 288, -16));
    let one = Bar {
        game: MissionPacks::Hipnotic,
        items: 1 << 25,
        ..Bar::default()
    };
    let p = one.pics();
    assert!(has(&p, "sb_eshld", 304, -16) && !named(&p, "sb_wsuit"));
    let standard = Bar {
        items: (1 << 24) | (1 << 25),
        ..Bar::default()
    };
    assert!(!named(&standard.pics(), "sb_wsuit"));
}

// spec HUD-5.1: Rogue's inventory bar by whether a powered-up weapon is active, and the
// powered-up weapon drawn over its plain one
#[test]
fn rogue_draws_its_powered_up_weapons() {
    let lava = 4096;
    let mut bar = Bar {
        game: MissionPacks::Rogue,
        items: 4 | 8,
        ..Bar::default()
    };
    bar.stats[stat::ACTIVEWEAPON] = lava << 1;
    let p = bar.pics();
    assert!(has(&p, "r_invbar1", 0, -24), "{p:?}");
    assert!(has(&p, "inv_snailgun", 72, -16));
    assert!(has(&p, "r_superlava", 72, -16), "slot (1 + 2) * 24");
    for (i, name) in ["r_lava", "r_superlava", "r_gren", "r_multirock", "r_plasma"]
        .into_iter()
        .enumerate()
    {
        bar.stats[stat::ACTIVEWEAPON] = lava << i;
        let p = bar.pics();
        let x = (i32::try_from(i).unwrap_or(0) + 2) * 24;
        assert!(has(&p, name, x, -16), "{name}: {p:?}");
    }
    bar.stats[stat::ACTIVEWEAPON] = lava;
    assert!(has(&bar.pics(), "r_invbar1", 0, -24), "at the lava nailgun");
    bar.stats[stat::ACTIVEWEAPON] = lava - 1;
    let p = bar.pics();
    assert!(has(&p, "r_invbar2", 0, -24));
    assert!(
        !p.iter()
            .any(|(n, _, _)| n.starts_with("r_") && n != "r_invbar2")
    );
    bar.stats[stat::ACTIVEWEAPON] = lava | 1;
    let p = bar.pics();
    assert!(has(&p, "r_invbar1", 0, -24));
    assert!(
        !named(&p, "r_lava"),
        "no powered-up weapon is that exact bit"
    );
    bar.stats[stat::ACTIVEWEAPON] = i32::MIN;
    assert!(has(&bar.pics(), "r_invbar2", 0, -24), "a signed comparison");
    let standard = Bar {
        stats: bar.stats,
        ..Bar::default()
    };
    assert!(has(&standard.pics(), "ibar", 0, -24));
}

// spec HUD-5.2: Rogue's shield and antigrav, bits 29 and 30, at x 288 and 304, in place of the
// sigils
#[test]
fn rogue_draws_its_items_in_place_of_the_sigils() {
    let bar = Bar {
        game: MissionPacks::Rogue,
        items: (1 << 28) | (1 << 29) | (1 << 30) | (1 << 31),
        ..Bar::default()
    };
    let p = bar.pics();
    assert!(has(&p, "r_shield1", 288, -16), "{p:?}");
    assert!(has(&p, "r_agrav1", 304, -16));
    assert!(!p.iter().any(|(n, _, _)| n.starts_with("sb_sigil")));
    let one = Bar {
        game: MissionPacks::Rogue,
        items: 1 << 30,
        ..Bar::default()
    };
    let p = one.pics();
    assert!(has(&p, "r_agrav1", 304, -16) && !named(&p, "r_shield1"));
    let both = Bar {
        game: MissionPacks::HipnoticRogue,
        items: (1 << 24) | (1 << 28) | (1 << 29),
        ..Bar::default()
    };
    let p = both.pics();
    assert!(has(&p, "sb_wsuit", 288, -16) && has(&p, "r_shield1", 288, -16));
    assert!(!named(&p, "sb_sigil1"));
}

// spec HUD-5.3: Rogue's armour and ammo pictures follow its RIT_ bits, the plasma ammo drawn
// as r_ammomulti and the multi-rockets as r_ammoplasma
#[test]
fn rogue_reads_its_armour_and_ammo_bits() {
    let at = |game: MissionPacks, items: i32, x: i32| {
        let bar = Bar {
            game,
            items,
            ..Bar::default()
        };
        bar.pics()
            .into_iter()
            .filter(|(n, px, py)| (*px, *py) == (x, 0) && !n.starts_with("num_") && n != "sbar")
            .map(|(n, _, _)| n)
            .collect::<Vec<_>>()
    };
    let armor = |game, items| at(game, items, 0);
    let ammo = |game, items| at(game, items, 224);
    assert_eq!(armor(MissionPacks::Rogue, 1 << 23), ["sb_armor1"]);
    assert_eq!(
        armor(MissionPacks::Rogue, (1 << 23) | (1 << 24)),
        ["sb_armor2"]
    );
    assert_eq!(
        armor(MissionPacks::Rogue, (1 << 24) | (1 << 25)),
        ["sb_armor3"]
    );
    assert!(
        armor(MissionPacks::Rogue, 8192 | 16384 | 32768).is_empty(),
        "id's armour bits are Rogue's weapons"
    );
    assert_eq!(armor(MissionPacks::Standard, 1 << 24), Vec::<String>::new());
    assert_eq!(ammo(MissionPacks::Rogue, 128), ["sb_shells"]);
    assert_eq!(
        ammo(MissionPacks::Rogue, 256),
        ["sb_nails"],
        "id's IT_SHELLS"
    );
    assert_eq!(ammo(MissionPacks::Rogue, 512), ["sb_rocket"]);
    assert_eq!(ammo(MissionPacks::Rogue, 1024), ["sb_cells"]);
    assert_eq!(ammo(MissionPacks::Rogue, 1 << 26), ["r_ammolava"]);
    assert_eq!(ammo(MissionPacks::Rogue, 1 << 27), ["r_ammomulti"]);
    assert_eq!(ammo(MissionPacks::Rogue, 1 << 28), ["r_ammoplasma"]);
    assert_eq!(
        ammo(MissionPacks::Rogue, (1 << 26) | 1024),
        ["sb_cells"],
        "the first in id's order"
    );
    assert_eq!(
        ammo(MissionPacks::Rogue, (1 << 27) | (1 << 28)),
        ["r_ammomulti"]
    );
    assert!(ammo(MissionPacks::Standard, 1 << 26).is_empty());
    assert_eq!(ammo(MissionPacks::Hipnotic, 256), ["sb_shells"]);
}

// spec HUD-5.4: in Rogue's team modes the face is the team border, the viewer's colours and
// frags, in the small digits on a shirt of row 0
#[test]
fn rogue_team_modes_draw_the_team_colours() {
    let team = |teamplay: f32, colors: i32, frags: i32| Bar {
        game: MissionPacks::Rogue,
        maxclients: 4,
        teamplay,
        scores: vec![Score {
            name: b"me".to_vec(),
            frags,
            colors,
        }],
        ..Bar::default()
    };
    let bar = team(4.0, 0x4d, 12);
    let p = bar.pics();
    assert!(has(&p, "r_teambord", 112, 0), "{p:?}");
    assert!(!p.iter().any(|(n, _, _)| n.starts_with("face")));
    assert_eq!(
        bar.fills(),
        [(113, 3, 22, 9, 0x40 + 8), (113, 12, 22, 9, 0xd0 + 8)]
    );
    let c = bar.chars();
    assert!(
        c.contains(&(113, 3, b' ')) && c.contains(&(120, 3, b'1')) && c.contains(&(127, 3, b'2')),
        "the frags as plain characters, spaces too: {c:?}"
    );
    let plain = team(6.0, 0x03, -5);
    let c = plain.chars();
    assert!(!c.iter().any(|&(x, y, _)| (x, y) == (113, 3)), "{c:?}");
    assert!(c.contains(&(120, 3, 15)), "'-' is 18 + '-' - '0'");
    assert!(c.contains(&(127, 3, 23)));
    assert_eq!(plain.fills()[0].4, 8);
    for teamplay in [3.0, 7.0, 0.0] {
        assert!(named(&team(teamplay, 0, 0).pics(), "face1"), "{teamplay}");
    }
    assert!(named(&team(3.5, 0, 0).pics(), "r_teambord"));
    assert!(named(&team(6.9, 0, 0).pics(), "r_teambord"));
    let single = Bar {
        maxclients: 1,
        ..team(4.0, 0, 0)
    };
    assert!(named(&single.pics(), "face1"));
    let hipnotic = Bar {
        game: MissionPacks::Hipnotic,
        ..team(4.0, 0, 0)
    };
    assert!(named(&hipnotic.pics(), "face1"));
    let both = Bar {
        game: MissionPacks::HipnoticRogue,
        ..team(4.0, 0, 0)
    };
    assert!(named(&both.pics(), "r_teambord"));
}

// spec CLIENT-3.4: each pack's flag adds to the other's, either clears standard_quake, and a
// directory named after a pack, in any letter case, turns its flag on
#[test]
fn the_game_holds_each_pack_flag() {
    use MissionPack::{Hipnotic, Rogue};
    assert_eq!(
        MissionPacks::Standard.with(Hipnotic),
        MissionPacks::Hipnotic
    );
    assert_eq!(MissionPacks::Standard.with(Rogue), MissionPacks::Rogue);
    assert_eq!(
        MissionPacks::Hipnotic.with(Hipnotic),
        MissionPacks::Hipnotic
    );
    assert_eq!(MissionPacks::Rogue.with(Rogue), MissionPacks::Rogue);
    assert_eq!(
        MissionPacks::Hipnotic.with(Rogue),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        MissionPacks::Rogue.with(Hipnotic),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        MissionPacks::HipnoticRogue.with(Hipnotic),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        MissionPacks::HipnoticRogue.with(Rogue),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        MissionPacks::for_game_dirs::<&str>(&[]),
        MissionPacks::Standard
    );
    assert_eq!(
        MissionPacks::for_game_dirs(&["Quoth"]),
        MissionPacks::Hipnotic
    );
    assert_eq!(
        MissionPacks::for_game_dirs(&["mymod", "ROGUE"]),
        MissionPacks::Rogue
    );
    assert_eq!(
        MissionPacks::for_game_dirs(&["rogue", "hipnotic"]),
        MissionPacks::HipnoticRogue
    );
    assert_eq!(
        MissionPacks::for_game_dirs(&["id1", "rogue2"]),
        MissionPacks::Standard
    );
    for (game, hipnotic, rogue) in [
        (MissionPacks::Standard, false, false),
        (MissionPacks::Hipnotic, true, false),
        (MissionPacks::Rogue, false, true),
        (MissionPacks::HipnoticRogue, true, true),
    ] {
        assert_eq!(game.has(Hipnotic), hipnotic, "{game:?}");
        assert_eq!(game.has(Rogue), rogue, "{game:?}");
        assert_eq!(
            game.server() == qs_sim::GameKind::Standard,
            !hipnotic && !rogue
        );
    }
}

// spec REND-13.11: QuakeSpasm's centre print is laid out on its 320 by 200 menu canvas, a line
// higher with the crosshair set; GLQuake's on the screen
#[test]
fn quakespasms_centre_print_is_on_the_menu_canvas() {
    let mut center = CenterPrint::default();
    center.set(b"Hi", 0.0, 2.0);
    let at = |layout, crosshair| {
        center.place(
            (0.0, CenterMode::Timed),
            layout,
            [1280, 800],
            8.0,
            crosshair,
        )
    };
    let first = |placed: Vec<Placed>| (placed[0].anchor, placed[0].item.clone());
    let ch = |x, y| HudItem::Char { x, y, ch: b'H' };
    assert_eq!(
        first(at(Layout::GlQuake, 1.0)),
        (Anchor::Screen, ch(632, 280))
    );
    assert_eq!(
        first(at(Layout::QuakeSpasm, 0.0)),
        (Anchor::Centered, ch(152, 70))
    );
    assert_eq!(
        first(at(Layout::QuakeSpasm, 2.0)),
        (Anchor::Centered, ch(152, 62))
    );
    assert_eq!(at(Layout::QuakeSpasm, 1.0).len(), 2);
}

// spec AGPLAY-2.4: the reading names the axe, which the bar draws no picture for, `axe`: id's
// and Hipnotic's `IT_AXE`, and Rogue's `RIT_AXE`, whose `IT_AXE` bit is its lava nailgun's
#[test]
fn the_reading_names_each_games_axe() {
    let weapon = |game: MissionPacks, active: i32| {
        let mut bar = Bar {
            game,
            ..Bar::default()
        };
        bar.stats[stat::ACTIVEWEAPON] = active;
        bar.reading().weapon
    };
    assert_eq!(weapon(MissionPacks::Standard, 4096), Some("axe"));
    assert_eq!(weapon(MissionPacks::Hipnotic, 4096), Some("axe"));
    assert_eq!(weapon(MissionPacks::Rogue, 2048), Some("axe"));
    assert_eq!(weapon(MissionPacks::Rogue, 4096), Some("r_lava"));
    assert_eq!(weapon(MissionPacks::Standard, 2048), None);
}

// spec AGPLAY-2.4: the weapons held are those the inventory row draws, and the axe, which it
// does not, is left out; Hipnotic's own follow, its grenade launcher named once, and Rogue's
// powered-up one while it is active
#[test]
fn the_reading_names_the_weapons_held() {
    let weapons = |game: MissionPacks, items: i32| {
        Bar {
            game,
            items,
            ..Bar::default()
        }
        .reading()
        .weapons
    };
    let shotgun_rockets_axe = 1 | 32 | 4096;
    assert_eq!(
        weapons(MissionPacks::Standard, shotgun_rockets_axe),
        ["shotgun", "srlaunch"]
    );
    assert!(weapons(MissionPacks::Standard, 4096).is_empty());
    let hipnotic = 1 | 16 | 1 << 7 | 1 << 16 | 1 << 23;
    assert_eq!(
        weapons(MissionPacks::Standard, hipnotic),
        ["shotgun", "rlaunch"]
    );
    assert_eq!(
        weapons(MissionPacks::Hipnotic, hipnotic),
        ["shotgun", "rlaunch", "laser", "mjolnir", "prox"]
    );
    let mut rogue = Bar {
        game: MissionPacks::Rogue,
        items: 4,
        ..Bar::default()
    };
    assert_eq!(rogue.reading().weapons, ["nailgun"]);
    rogue.stats[stat::ACTIVEWEAPON] = 4096;
    assert_eq!(rogue.reading().weapons, ["nailgun", "r_lava"]);
    let mut both = Bar {
        game: MissionPacks::HipnoticRogue,
        items: 1 << 7,
        ..Bar::default()
    };
    both.stats[stat::ACTIVEWEAPON] = 1 << 7;
    assert_eq!(both.reading().weapons, ["mjolnir"]);
}
