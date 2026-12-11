// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

use super::*;

/// The 320 by 200 screen, where nothing is centred, and a 640 by 480 one, where the text
/// drops `(480 - 200) >> 1`.
const SMALL: Hexen2Screen = Hexen2Screen { screen: [320, 200] };
const LARGE: Hexen2Screen = Hexen2Screen { screen: [640, 480] };
const LARGE_DROP: i32 = 140;

fn lines(message: &[u8], width: usize) -> Vec<&[u8]> {
    TextBreaks::find(message, width).lines(message).collect()
}

fn high(x: i32, y: i32, ch: u8) -> Placed {
    Placed {
        anchor: Anchor::Centered,
        item: HudItem::HighChar { x, y, ch },
    }
}

fn white(x: i32, y: i32, ch: u8) -> Placed {
    Placed {
        anchor: Anchor::Centered,
        item: HudItem::Char { x, y, ch },
    }
}

fn boxed(x: i32, y: i32, width: i32, lines: i32) -> Vec<Placed> {
    let mut out = Vec::new();
    text_box(&mut out, x, y, width, lines);
    out
}

fn story(message: &[u8], flags: i32, since: f32, lasting_time: i32) -> Story<'_> {
    Story {
        message,
        flags,
        since,
        lasting_time,
    }
}

// spec H2-24.1: an `@` ends a line and is not shown; the message's end ends the last.
#[test]
fn an_at_sign_breaks_the_line() {
    assert_eq!(lines(b"one two@three", 38), [&b"one two"[..], b"three"]);
    assert_eq!(lines(b"a@", 38), [&b"a"[..], b""]);
    assert_eq!(TextBreaks::find(b"", 38).count(), 1);
}

// spec H2-24.1: a full line breaks at its last space, which is dropped.
#[test]
fn a_full_line_breaks_at_its_last_space() {
    assert_eq!(lines(b"aaaa bbbb cc", 6), [&b"aaaa"[..], b"bbbb", b"cc"]);
}

// spec H2-24.1: a full line with no space breaks where it is, every character kept.
#[test]
fn a_full_line_with_no_space_breaks_where_it_is() {
    assert_eq!(lines(b"abcdefgh", 3), [&b"abc"[..], b"def", b"gh"]);
}

// spec H2-24.1: at most 27 lines.
#[test]
fn a_message_breaks_into_at_most_27_lines() {
    assert_eq!(TextBreaks::find(&[b'@'; 30], 38).count(), MAX_LINES);
    assert_eq!(TextBreaks::find(&[b'@'; 25], 38).count(), 26);
}

// spec H2-24.2: the centre print's lines are centred across and down the 320 by 200
// screen, in the font's second half.
#[test]
fn the_centre_print_is_centred_on_the_virtual_screen() {
    assert_eq!(
        SMALL.center_string(b"hi"),
        [high(152, 96, b'h'), high(160, 96, b'i')]
    );
    assert_eq!(
        LARGE.center_string(b"hi@x"),
        [
            high(152, 92 + LARGE_DROP, b'h'),
            high(160, 92 + LARGE_DROP, b'i'),
            high(156, 100 + LARGE_DROP, b'x'),
        ]
    );
}

// spec H2-24.3: an empty plaque draws nothing.
#[test]
fn an_empty_plaque_draws_nothing() {
    assert!(SMALL.plaque(b"").is_empty());
    assert!(SMALL.plaque(b"\0hidden").is_empty());
}

// spec H2-24.3: the plaque is broken at 26, boxed 30 wide at 32 from 16 above its first
// line, its lines centred.
#[test]
fn the_plaque_is_boxed_and_centred() {
    let mut expected = boxed(32, 80, 30, 3);
    expected.extend([high(152, 96, b'h'), high(160, 96, b'i')]);
    assert_eq!(SMALL.plaque(b"hi"), expected);
    let mut expected = boxed(32, 76 + LARGE_DROP, 30, 4);
    expected.extend(LARGE.center_string(b"twenty-six characters@wide plus more"));
    assert_eq!(
        LARGE.plaque(b"twenty-six characters wide plus more"),
        expected
    );
}

// spec H2-24.4: the objectives plaque needs `infolist.txt`'s lines and a message.
#[test]
fn the_objectives_plaque_needs_objectives() {
    let infos = InfoStrings::parse(b"find the key\n").unwrap_or_default();
    assert!(SMALL.info_plaque(b"hi", &InfoStrings::default()).is_empty());
    assert!(SMALL.info_plaque(b"", &infos).is_empty());
    let mut expected = boxed(15, 80, 34, 3);
    expected.extend([high(152, 96, b'h'), high(160, 96, b'i')]);
    assert_eq!(SMALL.info_plaque(b"hi", &infos), expected);
}

// spec H2-24.4: an objectives message of 27 lines is cut to 26.
#[test]
fn the_objectives_plaque_cuts_an_overflow_to_26_lines() {
    let infos = InfoStrings::parse(b"x\n").unwrap_or_default();
    assert_eq!(
        SMALL.info_plaque(&[b'@'; 30], &infos),
        boxed(15, -4 - 16, 34, 28)
    );
}

// spec H2-24.4: `CL_LoadInfoStrings` splits at the first line end the file has, and
// another line end moves the next line's start on a byte, so CR LF lines read whole and
// a stray line end in a file of the other kind cuts a byte off the next line's start.
#[test]
fn info_strings_read_each_line() {
    let lf = InfoStrings::parse(b"one\ntwo\n").unwrap_or_default();
    assert_eq!(lf.count(), 2);
    assert_eq!(lf.message([0b11, 0]), b"Objectives:@@one@@two");
    let crlf = InfoStrings::parse(b"one\r\ntwo\r\n").unwrap_or_default();
    assert_eq!(crlf, lf);
    let lf_cr = InfoStrings::parse(b"one\n\rtwo\n").unwrap_or_default();
    assert_eq!(lf_cr, lf);
    let mixed = InfoStrings::parse(b"one\ntwo\r\nsix\n").unwrap_or_default();
    assert_eq!(mixed.message([0b110, 0]), b"Objectives:@@wo@@six");
    let unended = InfoStrings::parse(b"last\nunended").unwrap_or_default();
    assert_eq!(unended.count(), 1);
}

// spec H2-24.4: a file with no line end, or one cut short by a NUL, has no lines.
#[test]
fn info_strings_need_a_line_end() {
    assert_eq!(InfoStrings::parse(b"no line end"), None);
    assert_eq!(InfoStrings::parse(b""), None);
    assert_eq!(InfoStrings::parse(b"cut\0\n"), None);
}

// spec H2-24.4: the second mask's bits are lines from 32, a line past the file's adds
// only its separator, and the message stops at 1023 bytes.
#[test]
fn the_objectives_message_reads_both_masks() {
    let mut file = Vec::new();
    for n in 0..=32 {
        file.extend_from_slice(format!("line {n}\n").as_bytes());
    }
    let infos = InfoStrings::parse(&file).unwrap_or_default();
    assert_eq!(infos.message([0, 1]), b"Objectives:@@line 32");
    assert_eq!(infos.message([0, 0b10]), b"Objectives:@@");
    assert_eq!(infos.message([0, 0]), b"Objectives:");
    let line = [[b'x'; 600].as_slice(), b"\n"].concat();
    let long = InfoStrings::parse(&line.repeat(2)).unwrap_or_default();
    let message = long.message([0b11, 0]);
    assert_eq!(message.len(), MAX_INFO - 1);
    assert!(message.starts_with(b"Objectives:@@xxx"));
}

// spec H2-24.5: 20 characters a second since the level was completed, centred, in the
// font's second half.
#[test]
fn the_story_prints_twenty_characters_a_second() {
    let printed = SMALL.story(story(b"abc", 0, 0.1, 0));
    assert_eq!(printed.items, [high(152, 96, b'a'), high(160, 96, b'b')]);
    assert_eq!(printed.lasted, Lasted::Showing);
    let printed = LARGE.story(story(b"ab@cd", 0, 0.15, 0));
    assert_eq!(
        printed.items,
        [
            high(152, 92 + LARGE_DROP, b'a'),
            high(160, 92 + LARGE_DROP, b'b'),
            high(156, 100 + LARGE_DROP, b'c'),
        ]
    );
}

// spec H2-24.5: `INTERMISSION_PRINT_WHITE` prints in the font's first half.
#[test]
fn a_white_story_prints_in_the_first_half() {
    let printed = SMALL.story(story(b"ab", PRINT_WHITE, 1.0, 0));
    assert_eq!(printed.items, [white(152, 96, b'a'), white(160, 96, b'b')]);
}

// spec H2-24.5: `INTERMISSION_PRINT_DELAY` holds the story 50 characters, 2.5 seconds.
#[test]
fn a_delayed_story_waits_two_and_a_half_seconds() {
    assert!(
        SMALL
            .story(story(b"ab", PRINT_DELAY, 2.5, 0))
            .items
            .is_empty()
    );
    assert_eq!(
        SMALL.story(story(b"ab", PRINT_DELAY, 2.55, 0)).items,
        [high(156, 96, b'a')]
    );
}

// spec H2-24.5: `INTERMISSION_PRINT_TOPMOST` starts at row 16 and `INTERMISSION_PRINT_TOP`
// at the centred row, neither dropped to the middle of a larger screen.
#[test]
fn a_story_at_the_top_is_not_dropped() {
    assert_eq!(
        LARGE.story(story(b"a", PRINT_TOPMOST, 1.0, 0)).items,
        [high(156, 16, b'a')]
    );
    assert_eq!(
        LARGE.story(story(b"a", PRINT_TOP, 1.0, 0)).items,
        [high(156, 96, b'a')]
    );
}

// spec H2-24.5: with every line out, a screen with a lasting time has lasted once the
// characters left reach 20 times it; one with none never has.
#[test]
fn a_story_lasts_its_time() {
    assert_eq!(SMALL.story(story(b"ab", 0, 1.0, 1)).lasted, Lasted::Showing);
    assert_eq!(SMALL.story(story(b"ab", 0, 1.1, 1)).lasted, Lasted::Over);
    assert_eq!(
        SMALL.story(story(b"ab", 0, 100.0, 0)).lasted,
        Lasted::Showing
    );
    assert_eq!(
        SMALL.story(story(b"ab@cd", 0, 0.1, 0)).lasted,
        Lasted::Showing
    );
}

// spec H2-24.6: the intro's centre print is a plaque whose lines end two rows above the
// screen's last whole row, boxed as the plaque is; an empty one draws nothing.
#[test]
fn the_bottom_plaque_sits_above_the_last_rows() {
    assert!(SMALL.bottom_plaque(b"").is_empty());
    let mut expected = boxed(32, 160, 30, 3);
    expected.extend([high(152, 176, b'h'), high(160, 176, b'i')]);
    assert_eq!(SMALL.bottom_plaque(b"hi"), expected);
    // 487 / 8 is 60 whole rows: two lines end two rows above, from row 56.
    let mut expected = boxed(32, 448 - 16, 30, 4);
    expected.extend([high(156, 448, b'a'), high(156, 456, b'b')]);
    assert_eq!(
        Hexen2Screen { screen: [640, 487] }.bottom_plaque(b"a@b"),
        expected
    );
}
