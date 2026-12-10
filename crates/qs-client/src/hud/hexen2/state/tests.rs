// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

use super::*;

/// The counts of a player holding `artifacts`, one each.
fn holding(artifacts: &[usize]) -> [f32; INVENTORY_SLOTS] {
    let mut counts = [0.0; INVENTORY_SLOTS];
    for &a in artifacts {
        if let Some(n) = counts.get_mut(a) {
            *n = 1.0;
        }
    }
    counts
}

/// A bar whose inventory holds `artifacts`, the selection sent taken.
fn stocked(artifacts: &[usize]) -> BarState {
    let mut bar = BarState::new();
    bar.inventory_changed(&holding(artifacts));
    bar.take_selection();
    bar
}

const PLAYING: (f32, i32) = (10.0, 0);
const VIEWSIZE: i32 = 100;

// spec H2-23.3: Sbar_Init sets the bar's height and target to its top half, 46.
#[test]
fn the_bar_starts_at_its_top_half() {
    let bar = BarState::new();
    assert_eq!((bar.height(), bar.target()), (46.0, 46.0));
    assert_eq!(BAR_TOTAL_HEIGHT.to_bits(), 144.0_f32.to_bits());
}

// spec H2-23.3: SB_ViewSizeChanged sinks the bar to -23 above size 110 or in an
// intermission, else rests it at 46, at once and only when either changed.
#[test]
fn resizing_sinks_or_rests_the_bar_at_once() {
    let mut bar = BarState::new();
    bar.resize(120, 0);
    assert_eq!((bar.height(), bar.target()), (-23.0, -23.0));
    bar.resize(110, 0);
    assert_eq!((bar.height(), bar.target()), (46.0, 46.0));
    bar.resize(100, 1);
    assert_eq!(bar.height(), -23.0);
    bar.resize(100, 0);
    bar.command(BarCommand::ShowInfo, PLAYING, VIEWSIZE);
    bar.move_bar(5.0, 0.01);
    let moved = bar.height();
    bar.resize(100, 0);
    assert_eq!(
        bar.height(),
        moved,
        "the same size and intermission change nothing"
    );
}

// spec H2-23.3: each frame the bar moves barspeed times its distance a second, at least
// half a pixel, never past its target.
#[test]
fn the_bar_eases_toward_its_target() {
    let mut bar = BarState::new();
    bar.command(BarCommand::ShowInfo, PLAYING, VIEWSIZE);
    bar.move_bar(5.0, 0.01);
    assert_eq!(bar.height(), 46.0 + 98.0 * 5.0 * 0.01);
    let before = bar.height();
    bar.move_bar(5.0, 0.0);
    assert_eq!(bar.height(), before + 0.5);
    bar.move_bar(5.0, 10.0);
    assert_eq!(bar.height(), 144.0);
    bar.command(BarCommand::HideInfo, PLAYING, VIEWSIZE);
    bar.move_bar(5.0, 0.0);
    assert_eq!(bar.height(), 143.5);
    bar.move_bar(5.0, 10.0);
    assert_eq!(bar.height(), 46.0);
}

// spec H2-23.3: SetChainPosition places the gem at health over max of 195 pixels, health
// held to 0 and max; eased at 5 times the distance a second, nothing within a tenth.
#[test]
fn the_chain_follows_health() {
    let mut bar = BarState::new();
    assert!(bar.set_chain(100.0, 100.0, (Chain::Immediate, 0.0)));
    assert_eq!(bar.chain(), 195.0);
    assert!(!bar.set_chain(150.0, 100.0, (Chain::Eased, 0.1)));
    assert!(bar.set_chain(-5.0, 100.0, (Chain::Eased, 0.1)));
    assert_eq!(bar.chain(), 195.0 - 195.0 * 5.0 * 0.1);
    bar.set_chain(0.0, 100.0, (Chain::Eased, 0.0));
    assert_eq!(bar.chain(), 97.5 - 0.5);
    bar.set_chain(50.0, 100.0, (Chain::Eased, 0.0));
    assert_eq!(bar.chain(), 97.5);
    bar.set_chain(0.0, 100.0, (Chain::Eased, 10.0));
    assert_eq!(bar.chain(), 0.0);
}

// spec H2-23.8: +showinfo raises the bar to 144 with misc/barmovup.wav, not again while
// held nor in an intermission; -showinfo lowers it to its rest with misc/barmovdn.wav.
#[test]
fn showinfo_raises_and_lowers_the_bar() {
    let mut bar = BarState::new();
    let up = bar.command(BarCommand::ShowInfo, PLAYING, VIEWSIZE);
    assert_eq!(up.sound, Some("misc/barmovup.wav"));
    assert_eq!((bar.target(), bar.info()), (144.0, Showing::Shown));
    assert_eq!(
        bar.command(BarCommand::ShowInfo, PLAYING, VIEWSIZE),
        BarOutcome::default()
    );
    let down = bar.command(BarCommand::HideInfo, PLAYING, 120);
    assert_eq!(down.sound, Some("misc/barmovdn.wav"));
    assert_eq!((bar.target(), bar.info()), (-23.0, Showing::Hidden));
    assert_eq!(
        bar.command(BarCommand::ShowInfo, (10.0, 1), VIEWSIZE),
        BarOutcome::default()
    );
    assert_eq!(bar.target(), -23.0);
}

// spec H2-23.8: +showdm and -showdm hold sb_ShowDM; toggle_dm counts dm_mode 0, 1, 2
// round, apart from the setting, which sets it again only when it changes.
#[test]
fn deathmatch_commands_hold_and_toggle() {
    let mut bar = BarState::new();
    bar.command(BarCommand::ShowDm, PLAYING, VIEWSIZE);
    assert_eq!(bar.dm(), Showing::Shown);
    bar.command(BarCommand::HideDm, PLAYING, VIEWSIZE);
    assert_eq!(bar.dm(), Showing::Hidden);
    bar.set_dm_setting(1.0);
    bar.command(BarCommand::ToggleDm, PLAYING, VIEWSIZE);
    assert_eq!(bar.dm_mode(), 2);
    bar.command(BarCommand::ToggleDm, PLAYING, VIEWSIZE);
    assert_eq!(bar.dm_mode(), 0);
    bar.set_dm_setting(1.0);
    assert_eq!(
        bar.dm_mode(),
        0,
        "an unchanged setting keeps the toggled mode"
    );
    bar.set_dm_setting(5.0);
    assert_eq!(
        bar.dm_mode(),
        2,
        "Sbar_SmallDeathmatchOverlay holds it to 2"
    );
}

// spec H2-23.4: SB_InvChanged keeps the held artifacts in their order, adds the new ones in
// slot order, selects the first when none was, and sends the selection plus one.
#[test]
fn a_changed_inventory_keeps_its_order() {
    let mut bar = BarState::new();
    bar.inventory_changed(&holding(&[5]));
    assert_eq!(bar.take_selection(), Some(6));
    bar.inventory_changed(&holding(&[3, 5, 9]));
    assert_eq!(bar.inventory().order(), [5, 3, 9]);
    assert_eq!(bar.inventory().selected(), Some(0));
    assert_eq!(
        bar.take_selection(),
        None,
        "nothing forced while the selection holds"
    );
    bar.inventory_changed(&holding(&[3, 9]));
    assert_eq!(bar.inventory().order(), [3, 9]);
    assert_eq!(bar.take_selection(), Some(4), "the selected artifact went");
    bar.inventory_changed(&holding(&[]));
    assert_eq!(bar.inventory().count(), 0);
    assert_eq!(bar.inventory().selected(), None, "C's count less one, -1");
}

// spec H2-23.4: a selection past the new count moves to the last artifact; a start past the
// count, or six icons or more before the selection, moves to the selection.
#[test]
fn a_changed_inventory_keeps_the_selection_in_range() {
    let mut bar = stocked(&[0, 1, 2, 3, 4, 5, 6, 7]);
    for _ in 0..8 {
        bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    }
    assert_eq!(
        (bar.inventory().start(), bar.inventory().selected()),
        (2, Some(7))
    );
    bar.inventory_changed(&holding(&[0, 1]));
    assert_eq!(bar.inventory().selected(), Some(1));
    assert_eq!(
        bar.inventory().start(),
        1,
        "start past the count moves to the selection"
    );

    let mut bar = stocked(&[0, 1, 2, 3, 4, 5, 6, 7]);
    for command in [BarCommand::InvLeft; 3]
        .into_iter()
        .chain([BarCommand::InvRight; 3])
    {
        bar.command(command, PLAYING, VIEWSIZE);
    }
    assert_eq!(
        (bar.inventory().start(), bar.inventory().selected()),
        (6, Some(1))
    );
    bar.inventory_changed(&holding(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]));
    assert_eq!(
        bar.inventory().start(),
        6,
        "five icons before the selection stay"
    );
    bar.inventory_changed(&holding(&(0..INVENTORY_SLOTS).collect::<Vec<_>>()));
    assert_eq!(bar.inventory().start(), 1, "ten icons before it move to it");

    let mut bar = stocked(&[0]);
    bar.inventory_changed(&holding(&[0]));
    assert_eq!(bar.inventory().start(), 0);
}

// spec H2-23.8: invleft and invright open a closed inventory first, then move the selection,
// scrolling the six icons at their ends, each for four seconds with misc/invmove.wav.
#[test]
fn inventory_moves_open_then_scroll() {
    let mut bar = stocked(&[0, 1, 2, 3, 4, 5, 6, 7]);
    let opened = bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    assert_eq!(opened.sound, Some("misc/invmove.wav"));
    assert_eq!((bar.open(), bar.hide_time()), (Showing::Shown, 14.0));
    assert_eq!(bar.inventory().selected(), Some(0));
    for _ in 0..5 {
        bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    }
    assert_eq!(
        (bar.inventory().start(), bar.inventory().selected()),
        (0, Some(5))
    );
    bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    assert_eq!(
        (bar.inventory().start(), bar.inventory().selected()),
        (1, Some(6))
    );
    let mut bar = stocked(&[0, 1, 2, 3, 4, 5, 6, 7]);
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    assert_eq!(
        (bar.inventory().start(), bar.inventory().selected()),
        (7, Some(7))
    );
    bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    assert_eq!(bar.inventory().selected(), Some(0));
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    assert_eq!(bar.inventory().selected(), Some(7));
}

// spec H2-23.8: with nothing held or in an intermission the inventory commands do nothing.
#[test]
fn inventory_commands_need_an_artifact_and_play() {
    let mut empty = BarState::new();
    for command in [BarCommand::InvLeft, BarCommand::InvUse, BarCommand::InvDrop] {
        assert_eq!(
            empty.command(command, PLAYING, VIEWSIZE),
            BarOutcome::default()
        );
    }
    assert_eq!(empty.open(), Showing::Hidden);
    let mut bar = stocked(&[2]);
    let intermission = (10.0, 1);
    assert_eq!(
        bar.command(BarCommand::InvRight, intermission, VIEWSIZE),
        BarOutcome::default()
    );
    assert_eq!(bar.take_selection(), None);
}

// spec H2-23.8: invuse sends the selection, closes and gives impulse 23 with
// misc/invuse.wav; invdrop the same with impulse 44 and no sound; invoff only closes.
#[test]
fn using_and_dropping_send_the_selection() {
    let mut bar = stocked(&[4, 6]);
    bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    bar.command(BarCommand::InvRight, PLAYING, VIEWSIZE);
    let used = bar.command(BarCommand::InvUse, PLAYING, VIEWSIZE);
    assert_eq!(
        used,
        BarOutcome {
            sound: Some("misc/invuse.wav"),
            impulse: Some(23)
        }
    );
    assert_eq!(
        (bar.open(), bar.take_selection()),
        (Showing::Hidden, Some(7))
    );
    let dropped = bar.command(BarCommand::InvDrop, PLAYING, VIEWSIZE);
    assert_eq!(
        dropped,
        BarOutcome {
            sound: None,
            impulse: Some(44)
        }
    );
    assert_eq!(bar.take_selection(), Some(7), "forced even while closed");
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    bar.command(BarCommand::InvOff, PLAYING, VIEWSIZE);
    assert_eq!((bar.open(), bar.take_selection()), (Showing::Hidden, None));
}

// spec H2-23.4: Inv_Update (false) sends and closes only an open inventory.
#[test]
fn a_closing_update_needs_an_open_inventory() {
    let mut bar = stocked(&[1]);
    bar.update(Update::Closing);
    assert_eq!(bar.take_selection(), None);
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    bar.update(Update::Closing);
    assert_eq!(
        (bar.open(), bar.take_selection()),
        (Showing::Hidden, Some(2))
    );
}

// spec H2-23.4: SB_InvReset empties and closes the inventory.
#[test]
fn resetting_empties_the_inventory() {
    let mut bar = stocked(&[1, 2]);
    bar.command(BarCommand::InvLeft, PLAYING, VIEWSIZE);
    bar.reset_inventory();
    assert_eq!(bar.inventory(), &Inventory::default());
    assert_eq!(bar.open(), Showing::Hidden);
}
