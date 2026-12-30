// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Consoles without a program: their text, the footers and what is selected.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_bytes::unicode::Encoding;

use super::{
    Align, Clicks, Console, ConsoleId, Consoles, Copied, Depth, Dragging, Extends, Hold, Place,
    PrintRules, Selection, Spot, shown_text,
};

const RULES: PrintRules = PrintRules {
    encoding: Encoding::Quake,
    most_lines: 5,
    stamp: Vec::new(),
    align: Align::Left,
};

fn printed(text: &str) -> Console {
    let mut console = Console::default();
    console.print(text.as_bytes(), &RULES);
    // As they are once they have been drawn.
    for number in 0..=console.line_count() {
        console.set_rows(Place::Log(number), 1);
    }
    console
}

fn text_of(console: &Console, place: Place) -> String {
    let line = console.line(place).unwrap();
    String::from_utf8(shown_text(&line.text, 1000, Encoding::Quake)).unwrap()
}

fn footer(console: &Console) -> Vec<String> {
    let last = console.last_footer().map_or(0, |last| match last {
        Place::Footer(last) => last.saturating_add(1),
        Place::Log(_) | Place::Completion => 0,
    });
    (0..last)
        .map(|number| text_of(console, Place::Footer(number)))
        .collect()
}

fn select(console: &mut Console, (first, start): (usize, usize), (last, end): (usize, usize)) {
    let spot = |line, offset| {
        Some(Spot {
            place: Place::Log(line),
            offset,
        })
    };
    console.selection = Selection {
        start: spot(first, start),
        end: spot(last, end),
    };
}

// spec CSM-28.4: the oldest line goes when there are too many, and its selection with it
#[test]
fn a_console_forgets_its_oldest_lines() {
    let mut console = printed("0\n1\n2\n3\n");
    select(&mut console, (0, 0), (1, 1));
    console.print(b"4\n5\n", &RULES);
    assert_eq!(console.line_count(), 5);
    assert!(console.line(Place::Log(0)).is_none());
    assert_eq!(text_of(&console, Place::Log(1)), "1");
    assert_eq!(console.selection.start, None);
    assert!(console.selection.end.is_some());
    console.clear();
    assert_eq!((console.line_count(), console.selection.end), (0, None));
}

// spec CSM-28.5: remarks below the text are split at the ends of lines, and the last one adds no line
#[test]
fn a_footer_is_split_into_lines() {
    let mut console = printed("");
    console.set_footer(b"one\ntwo\n", Encoding::Quake);
    assert_eq!(footer(&console), ["one", "two"]);
    console.add_footer(b" more\nthree", Encoding::Quake);
    assert_eq!(footer(&console), ["one", "two more", "three"]);
    console.set_footer(b"\nfour", Encoding::Quake);
    assert_eq!(footer(&console), ["four"]);
    console.set_footer(b"", Encoding::Quake);
    assert_eq!(footer(&console), [""; 0]);
}

// spec CSM-28.6: the text goes up and down by rows, no further than its ends
#[test]
fn a_console_scrolls_between_its_ends() {
    let mut console = printed("0\n1\n2\n3\n");
    assert_eq!(console.bottom().2, Depth::Last);
    assert!(!console.scroll_down(2.0));
    assert!(console.scroll_up(2.0));
    assert_eq!(console.bottom(), (Place::Log(2), 0.0, Depth::Back));
    assert!(console.scroll_up(8.0));
    assert_eq!(console.bottom().0, Place::Log(0));
    assert!(!console.scroll_up(1.0));
    // New text does not move what is looked at.
    console.print(b"4\n", &RULES);
    assert_eq!(console.bottom().0, Place::Log(0));
    assert!(console.show_newest());
    assert!(!console.show_newest());
    assert!(console.show_oldest());
    assert!(!console.show_oldest());
    assert!(console.scroll_down(1.0));
    assert_eq!(console.bottom().0, Place::Log(1));
}

// spec CSM-28.6: a held button moves the text with the mouse
#[test]
fn the_mouse_drags_the_text() {
    let mut console = printed("0\n1\n2\n3\n");
    assert_eq!(console.drag(8.0).1, Hold::Free);
    console.start_scroll(Dragging::ScrollRight);
    console.mouse = [0.0, 20.0];
    assert_eq!(console.drag(8.0).1, Hold::Pressed);
    assert_eq!(console.bottom(), (Place::Log(2), 0.5, Depth::Back));
    console.mouse = [0.0, 200.0];
    console.drag(8.0);
    assert_eq!(console.bottom(), (Place::Log(0), 1.0, Depth::Back));
    console.mouse = [0.0, -200.0];
    console.drag(8.0);
    assert_eq!(console.bottom(), (Place::Log(4), 0.0, Depth::Last));
}

// spec CSM-28.7: one character stands for its word, a link is taken whole, and marks only on request
#[test]
fn a_selection_is_copied() {
    let mut console = printed("see maps/e1m1.bsp, ok\n^1a ^[li nk\\key\\1^] b\n");
    let copy = |console: &Console, copied| {
        let text = console.copy(copied, Encoding::Quake);
        text.map(|text| String::from_utf8(text).unwrap())
    };
    select(&mut console, (0, 10), (0, 11));
    assert_eq!(copy(&console, Copied::Plain).as_deref(), Some("maps/e1m1"));
    assert_eq!(copy(&console, Copied::Link), None);
    select(&mut console, (0, 2), (0, 5));
    assert_eq!(copy(&console, Copied::Plain).as_deref(), Some("e m"));
    // The first glyph of the link is its hidden mark.
    select(&mut console, (1, 4), (1, 6));
    assert_eq!(
        copy(&console, Copied::Link).as_deref(),
        Some("^[li nk\\key\\1^]")
    );
    select(&mut console, (0, 19), (1, 1));
    assert_eq!(copy(&console, Copied::Plain).as_deref(), Some("ok\na"));
    console.selection = Selection::default();
    assert_eq!(copy(&console, Copied::Plain), None);
}

// spec CSM-28.6: two clicks are one double click when they are soon after each other at one place
#[test]
fn clicks_are_told_from_drags() {
    let mut console = printed("word\n");
    assert_eq!(console.start_selection(1.0, Extends::No), Clicks::One);
    console.end_selection(1.1);
    assert_eq!(console.dragging, Dragging::Tapped);
    assert_eq!(console.start_selection(1.2, Extends::No), Clicks::Two);
    assert_eq!(console.start_selection(3.0, Extends::No), Clicks::One);
    console.mouse = [10.0, 0.0];
    console.end_selection(3.1);
    assert_eq!(console.dragging, Dragging::Selected);
    assert_eq!(console.start_selection(3.2, Extends::Yes), Clicks::One);
    // Shift has the selection go on from the first click.
    assert_eq!(console.drag(8.0).0, [[0.0, 0.0], [10.0, 0.0]]);
}

// spec CSM-28.1: the names of the consoles, and the one that comes after a closed or hidden one
#[test]
fn consoles_are_found_and_cycled() {
    let mut consoles = Consoles::default();
    let main = consoles.current();
    assert!(consoles.is_main(main));
    let [a, b] = ["a", "b"].map(|name| consoles.named_or_new(name.as_bytes()));
    assert_eq!(consoles.named(b"head"), Some(main));
    assert_eq!(consoles.named(b"current"), Some(main));
    assert_eq!(consoles.named_or_new(b"a"), a);
    assert_eq!(consoles.next(a).map(Console::id), Some(b));
    consoles.get_mut(a).unwrap().is_hidden = true;
    consoles.cycle();
    assert_eq!(consoles.current(), b);
    consoles.cycle();
    assert_eq!(consoles.current(), main);
    consoles.close(main);
    assert_eq!(consoles.current(), a);
    // The next text for the main console makes it again.
    consoles.print(b"new\n", &RULES);
    let made = consoles.named(b"").unwrap();
    assert!(consoles.is_main(made) && made != ConsoleId::default());
    assert_eq!(consoles.get(made).unwrap().title(), b"MAIN");
}
