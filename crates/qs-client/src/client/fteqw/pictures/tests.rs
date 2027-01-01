// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_sim::Message;

use crate::client::fteqw::tests::{QUAKE, hear, in_a_level};
use crate::fitz_tests::{msg, serverinfo};
use crate::hud::{Anchor, HudItem, LmpX};
use crate::{Client, Event, KeyDest};

const SHOW: i32 = 69;
const HIDE: i32 = 70;
const MOVE: i32 = 71;
const UPDATE: i32 = 72;
const INTERMISSION: i32 = 30;
const SCREEN: [i32; 2] = [640, 480];

/// Each picture on a screen of 640 by 480, with its place.
fn shown(client: &mut Client) -> Vec<(String, i32, i32)> {
    let hud = client.hud(SCREEN, KeyDest::Game);
    let pictures = hud.overlay.into_iter().filter_map(|placed| {
        assert_eq!(placed.anchor, Anchor::Screen);
        match placed.item {
            HudItem::Lmp {
                path,
                x: LmpX::At(x),
                y,
            } => Some((path, x, y)),
            _ => None,
        }
    });
    pictures.collect()
}

fn tell(client: &mut Client, write: impl FnOnce(&mut Message)) -> Vec<Event> {
    let mut message = msg(QUAKE);
    write(&mut message);
    hear(client, message.take()).unwrap()
}

/// Shows the picture `path` in `slot`.
fn show(client: &mut Client, slot: &str, path: &str, (zone, x, y): (i32, i32, i32)) -> Vec<Event> {
    tell(client, |message| {
        message.write_byte(SHOW);
        message.write_byte(zone);
        message.write_string(slot.as_bytes());
        message.write_string(path.as_bytes());
        message.write_short(x);
        message.write_short(y);
    })
}

// spec FTENET-7.9: a picture is shown, moved, changed and hidden by its slot
#[test]
fn a_picture_by_its_slot() {
    let mut client = in_a_level();
    let picture = |path: &str, x: i32, y: i32| (path.to_owned(), x, y);
    let events = show(&mut client, "a", "gfx/a", (0, 1, 2));
    assert_eq!(events, [Event::Picture("gfx/a".to_owned())]);
    show(&mut client, "b", "gfx/b", (0, 3, 4));
    let both = [picture("gfx/a", 1, 2), picture("gfx/b", 3, 4)];
    assert_eq!(shown(&mut client), both);

    let events = tell(&mut client, |message| {
        message.write_byte(UPDATE);
        message.write_string(b"a");
        message.write_string(b"gfx/c");
        message.write_byte(MOVE);
        message.write_string(b"b");
        message.write_byte(2);
        message.write_short(5);
        message.write_short(6);
    });
    assert_eq!(events, [Event::Picture("gfx/c".to_owned())]);
    let changed = [picture("gfx/c", 1, 2), picture("gfx/b", 5, 474)];
    assert_eq!(shown(&mut client), changed);

    // A demo that starts now begins with both.
    let state = client.demo_state();
    let mut player = client.for_same_server();
    hear(&mut player, serverinfo(QUAKE)).unwrap();
    hear(&mut player, state).unwrap();
    assert_eq!(shown(&mut player), changed);

    tell(&mut client, |message| {
        message.write_byte(HIDE);
        message.write_string(b"a");
        // One that no slot has is nothing to hide.
        message.write_byte(HIDE);
        message.write_string(b"none");
        // One that is moved before it has a file shows nothing yet.
        message.write_byte(MOVE);
        message.write_string(b"late");
        message.write_byte(0);
        message.write_short(7);
        message.write_short(8);
    });
    assert_eq!(shown(&mut client), [picture("gfx/b", 5, 474)]);
    tell(&mut client, |message| {
        message.write_byte(UPDATE);
        message.write_string(b"late");
        message.write_string(b"gfx/late");
    });
    assert_eq!(shown(&mut client).last(), Some(&picture("gfx/late", 7, 8)));

    // No picture is over an intermission, and the next level has none.
    tell(&mut client, |message| message.write_byte(INTERMISSION));
    let over = shown(&mut client);
    assert!(over.iter().all(|(path, ..)| path != "gfx/b"), "{over:?}");
    hear(&mut client, serverinfo(QUAKE)).unwrap();
    assert_eq!(shown(&mut client), []);
}

// spec FTENET-7.9: where the place of a picture counts from
#[test]
fn a_picture_in_each_part_of_the_screen() {
    for (zone, x, y, place) in [
        (0, 10, 20, (10, 20)),
        (1, 10, 20, (630, 20)),
        (2, 10, 20, (10, 460)),
        (3, 10, 20, (630, 460)),
        (4, 7990, 8020, (310, 260)),
        (5, 7990, 20, (310, 20)),
        (6, 7990, 20, (310, 460)),
        (7, 10, 8020, (10, 260)),
        (8, 10, 8020, (630, 260)),
        (20, 10, 20, (10, 20)),
        (21, -10, 20, (630, 20)),
        (22, 10, -20, (10, 460)),
        (23, -10, -20, (630, 460)),
        (24, -10, 20, (310, 260)),
        (25, -10, 20, (310, 20)),
        (26, -10, -20, (310, 460)),
        (27, 10, 20, (10, 260)),
        (28, -10, 20, (630, 260)),
        (99, 10, 20, (10, 20)),
    ] {
        let mut client = in_a_level();
        show(&mut client, "a", "gfx/a", (zone, x, y));
        let wanted = ("gfx/a".to_owned(), place.0, place.1);
        assert_eq!(shown(&mut client), [wanted], "{zone}");
    }
}
