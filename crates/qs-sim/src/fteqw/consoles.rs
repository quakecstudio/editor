// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/console.c, Con_Finit, Con_Destroy, Con_FindConsole, Con_Create, Con_GetMain, Con_ClearCon, Con_ResizeLineBuffer, Con_InsertConChars, Con_PrintCon, Con_CycleConsole, Con_FooterMarked, Con_Footerf, Con_IsTokenChar, Con_ExpandConsoleSelection, Con_CopyConsole
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, Key_GetConsoleSelectionBox, Key_ConsoleRelease, Key_Console

//! The consoles of a client: the main one, where the engine prints, and those that a program has
//! made (CSM-28).

use std::collections::VecDeque;

use qc_builtins::fte::funstring::{Drawn, Glyph, Ink, Marks, drawn, marked_text, shown_text};
use qc_vm::convert::int_to_float;
use qs_bytes::unicode::Encoding;

use super::input_line::InputLine;

/// The longest name of a console, and of its title and its picture.
const LONGEST_NAME: usize = 127;
/// `MAXPRINTMSG`: how many characters are printed at once.
const PRINT_ROOM: usize = 4096;
/// The longest line, whose length FTE counts in 16 bits.
const LONGEST_LINE: usize = 65529;
/// The most of a selection that is copied, in bytes.
const COPY_ROOM: usize = 1024 * 1024;
/// How far the mouse may move between a button's going down and up, and how long that may take, for
/// it to be a click.
const CLICK_ROOM: f32 = 5.0;
const CLICK_SECONDS: f64 = 0.4;
/// How far apart the two halves of a double click may be.
const DOUBLE_CLICK_ROOM: f32 = 3.0;

/// A console of a client's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsoleId(u32);

/// A line of a console.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub text: Vec<Drawn>,
    /// `numlines`: how many rows it had as it was last drawn.
    pub rows: i32,
    pub align: Align,
}

/// Where the text of a line is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Centre,
}

/// Which line is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// One that was printed, by its number since the console was made or cleared.
    Log(usize),
    /// One of the remarks below them.
    Footer(usize),
    /// The commands that the typed text may become.
    Completion,
}

/// A character of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub place: Place,
    pub offset: usize,
}

/// `selstartline` and `selendline`: the text that is selected, or that the mouse is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub start: Option<Spot>,
    pub end: Option<Spot>,
}

/// `buttonsdown`: what a button of the mouse is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dragging {
    #[default]
    Nothing,
    /// The left button moves the text up and down.
    Scroll,
    /// The right button does.
    ScrollRight,
    Select,
    /// The button came up. The next drawing finds the text that was selected.
    Selected,
    /// The same after a click.
    Tapped,
}

/// How a text is printed.
#[derive(Clone, Debug)]
pub struct PrintRules {
    pub encoding: Encoding,
    /// `con_maxlines`: how many lines a console keeps.
    pub most_lines: usize,
    /// What stands at the start of each line, such as the time.
    pub stamp: Vec<u8>,
    pub align: Align,
}

/// What of a selection is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    /// Its characters alone.
    Plain,
    /// With the marks for colours and links.
    Marked,
    /// The same, when it is a link.
    Link,
}

/// `Con_IsTokenChar`: whether a character is part of a word.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WordPart {
    Never,
    Always,
    /// Not at the end of the word.
    NotLast,
    /// Only when more of the word comes after it.
    Between,
}

impl WordPart {
    fn of(code: u32) -> Self {
        let Some(character) = u8::try_from(code).ok().filter(u8::is_ascii) else {
            return Self::Always;
        };
        match character {
            b'/' | b'\\' => Self::NotLast,
            b'.' | b':' => Self::Between,
            b'[' | b']' | b'_' => Self::Always,
            _ if character.is_ascii_alphanumeric() => Self::Always,
            _ => Self::Never,
        }
    }
}

/// A text with an end, and what it is a part of.
fn cut(text: &[u8]) -> Vec<u8> {
    text.get(..LONGEST_NAME).unwrap_or(text).to_vec()
}

/// `console_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct Console {
    id: ConsoleId,
    name: Vec<u8>,
    title: Vec<u8>,
    /// The name of a picture for its background.
    pub back_image: Vec<u8>,
    /// The shader with a video for it.
    pub video: Option<Vec<u8>>,
    lines: VecDeque<Line>,
    /// The number of the first of `lines`.
    first: usize,
    /// The line at the bottom, and how many rows below it are out of sight.
    bottom: usize,
    scroll: f32,
    /// The next character replaces the line, as the last one was a carriage return.
    replaces: bool,
    /// `unseentext`: not 0 when something was printed since a program made it 0.
    pub unseen: i32,
    pub marks: Marks,
    /// Whether its text is UTF-8 whatever the setting says.
    pub is_utf8: bool,
    /// Whether the list of consoles does not show it.
    pub is_hidden: bool,
    /// Whether what is typed goes to it.
    pub has_keys: bool,
    footer: Vec<Line>,
    pub completion: Option<Line>,
    pub selection: Selection,
    /// `CONF_KEEPSELECTION`: the selection stays as the mouse moves.
    pub keeps_selection: bool,
    pub dragging: Dragging,
    /// `mousecursor` and `mousedown`: where the mouse is, and where its button went down.
    pub mouse: [f32; 2],
    pressed_at: [f32; 2],
    pressed_when: Option<f64>,
}

impl Default for Console {
    fn default() -> Self {
        Self {
            id: ConsoleId::default(),
            name: Vec::new(),
            title: Vec::new(),
            back_image: Vec::new(),
            video: None,
            lines: [Line::default()].into(),
            first: 0,
            bottom: 0,
            scroll: 0.0,
            replaces: false,
            unseen: 0,
            marks: Marks::Read,
            is_utf8: false,
            is_hidden: false,
            has_keys: false,
            footer: Vec::new(),
            completion: None,
            selection: Selection::default(),
            keeps_selection: false,
            dragging: Dragging::Nothing,
            mouse: [0.0; 2],
            pressed_at: [0.0; 2],
            pressed_when: None,
        }
    }
}

impl Console {
    fn new(id: ConsoleId, name: &[u8]) -> Self {
        Self {
            id,
            name: cut(name),
            title: cut(name),
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn id(&self) -> ConsoleId {
        self.id
    }

    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name
    }

    #[must_use]
    pub fn title(&self) -> &[u8] {
        &self.title
    }

    /// The main console keeps its name, which is none, and no console loses its own.
    pub fn set_name(&mut self, name: &[u8]) {
        if !name.is_empty() && !self.name.is_empty() {
            self.name = cut(name);
        }
    }

    pub fn set_title(&mut self, title: &[u8]) {
        self.title = cut(title);
    }

    /// `linecount`: how many lines have ended.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.lines.len().saturating_sub(1)
    }

    /// The number of the line that is printed on.
    fn last(&self) -> usize {
        self.first.saturating_add(self.line_count())
    }

    /// `Con_ClearCon`. How it reads marks is forgotten too.
    pub fn clear(&mut self) {
        self.lines = [Line::default()].into();
        self.first = 0;
        self.bottom = 0;
        self.selection = Selection::default();
        self.marks = Marks::Read;
        self.is_utf8 = false;
    }

    const fn encoding(&self, encoding: Encoding) -> Encoding {
        if self.is_utf8 {
            Encoding::Utf8Forced
        } else {
            encoding
        }
    }

    /// `Con_PrintCon` (CSM-28.4).
    pub fn print(&mut self, text: &[u8], rules: &PrintRules) {
        let encoding = self.encoding(rules.encoding);
        let text = drawn(&Glyph::PLAIN.parse(text, PRINT_ROOM, self.marks, encoding));
        if !text.is_empty() {
            self.unseen = 1;
        }
        for glyph in text {
            match u8::try_from(glyph.code) {
                Ok(b'\r') if !glyph.is_hidden() => self.replaces = true,
                Ok(b'\n') if !glyph.is_hidden() => self.end_line(rules),
                _ => self.put(glyph, rules),
            }
        }
    }

    fn end_line(&mut self, rules: &PrintRules) {
        self.replaces = false;
        while self.line_count() >= rules.most_lines && self.line_count() > 0 {
            let oldest = Place::Log(self.first);
            let is_kept = |spot: &Spot| spot.place != oldest;
            self.selection.start = self.selection.start.filter(is_kept);
            self.selection.end = self.selection.end.filter(is_kept);
            self.lines.pop_front();
            self.first = self.first.saturating_add(1);
            self.bottom = self.bottom.max(self.first);
        }
        let ended = self.last();
        if let Some(line) = self.lines.back_mut() {
            line.align = rules.align;
        }
        self.lines.push_back(Line::default());
        if self.bottom == ended && self.scroll == 0.0 {
            self.bottom = self.last();
        }
    }

    fn put(&mut self, glyph: Drawn, rules: &PrintRules) {
        let Some(line) = self.lines.back_mut() else {
            return;
        };
        if core::mem::take(&mut self.replaces) {
            line.text.clear();
        }
        line.rows = line.rows.max(1);
        if line.text.is_empty() && rules.align == Align::Left {
            let stamp = Glyph::PLAIN.parse(&rules.stamp, PRINT_ROOM, Marks::Read, rules.encoding);
            line.text = drawn(&stamp);
        }
        if line.text.len() < LONGEST_LINE {
            line.text.push(glyph);
        }
    }

    /// `Con_Footerf`: puts a remark below the text.
    pub fn set_footer(&mut self, text: &[u8], encoding: Encoding) {
        let of_footer = |spot: &Spot| !matches!(spot.place, Place::Footer(_));
        self.selection.start = self.selection.start.filter(of_footer);
        self.selection.end = self.selection.end.filter(of_footer);
        self.footer.clear();
        self.add_footer(text, encoding);
    }

    /// The same, after the remark that is there.
    pub fn add_footer(&mut self, text: &[u8], encoding: Encoding) {
        if text.is_empty() {
            return;
        }
        let text = Glyph::inked(Ink::Yellow).parse(text, PRINT_ROOM, Marks::Read, encoding);
        let mut text = drawn(&text);
        let is_end = |glyph: &Drawn| glyph.code == u32::from(b'\n');
        text.pop_if(|glyph| is_end(glyph));
        for (place, part) in text.split(is_end).enumerate() {
            match self.footer.last_mut() {
                Some(line) if place == 0 => line.text.extend_from_slice(part),
                _ if place == 0 && part.is_empty() => {}
                _ => self.footer.push(Line {
                    text: part.to_vec(),
                    ..Line::default()
                }),
            }
        }
    }

    #[must_use]
    pub fn line(&self, place: Place) -> Option<&Line> {
        match place {
            Place::Log(number) => self.lines.get(number.checked_sub(self.first)?),
            Place::Footer(number) => self.footer.get(number),
            Place::Completion => self.completion.as_ref(),
        }
    }

    pub(super) fn set_rows(&mut self, place: Place, rows: i32) {
        let line = match place {
            Place::Log(number) => {
                let number = number.checked_sub(self.first);
                number.and_then(|number| self.lines.get_mut(number))
            }
            Place::Footer(number) => self.footer.get_mut(number),
            Place::Completion => self.completion.as_mut(),
        };
        if let Some(line) = line {
            line.rows = rows;
        }
    }

    /// The line above one.
    pub(super) fn older(&self, place: Place) -> Option<Place> {
        let above = match place {
            Place::Log(number) => Place::Log(number.checked_sub(1)?),
            Place::Footer(number) => Place::Footer(number.checked_sub(1)?),
            Place::Completion => return None,
        };
        self.line(above).map(|_| above)
    }

    /// The line below one.
    fn newer(&self, place: Place) -> Option<Place> {
        let below = match place {
            Place::Log(number) => Place::Log(number.saturating_add(1)),
            Place::Footer(number) => Place::Footer(number.saturating_add(1)),
            Place::Completion => return None,
        };
        self.line(below).map(|_| below)
    }

    /// `display`: the line at the bottom, how many of its rows are out of sight, and whether it is
    /// the last one.
    pub(super) fn bottom(&self) -> (Place, f32, Depth) {
        let depth = if self.bottom == self.last() {
            Depth::Last
        } else {
            Depth::Back
        };
        (Place::Log(self.bottom), self.scroll, depth)
    }

    /// The remark at the very bottom.
    pub(super) fn last_footer(&self) -> Option<Place> {
        self.footer.len().checked_sub(1).map(Place::Footer)
    }

    fn rows_of(&self, number: usize) -> f32 {
        let line = self.line(Place::Log(number));
        int_to_float(line.map_or(0, |line| line.rows))
    }

    /// Goes up by `rows`; whether there was anything above.
    pub(super) fn scroll_up(&mut self, rows: f32) -> bool {
        if self.bottom <= self.first {
            return false;
        }
        self.scroll += rows;
        while self.scroll >= self.rows_of(self.bottom) && self.bottom > self.first {
            self.scroll -= self.rows_of(self.bottom);
            self.bottom = self.bottom.saturating_sub(1);
        }
        true
    }

    /// Goes down by `rows`; whether there was anything below.
    pub(super) fn scroll_down(&mut self, rows: f32) -> bool {
        if self.bottom >= self.last() {
            return false;
        }
        self.scroll -= rows;
        while self.scroll < 0.0 && self.bottom < self.last() {
            self.bottom = self.bottom.saturating_add(1);
            self.scroll += self.rows_of(self.bottom);
        }
        if self.bottom.saturating_add(1) >= self.last() {
            self.show_newest();
        }
        true
    }

    /// Shows the first line at the bottom; whether it was not there.
    pub(super) fn show_oldest(&mut self) -> bool {
        let moves = self.bottom != self.first;
        if moves {
            self.scroll = 0.0;
            self.bottom = self.first;
        }
        moves
    }

    /// Shows the last line; whether it was not there.
    pub(super) fn show_newest(&mut self) -> bool {
        let moves = self.bottom != self.last();
        if moves {
            self.scroll = 0.0;
            self.bottom = self.last();
        }
        moves
    }

    /// `Key_GetConsoleSelectionBox`: moves the text with the mouse when its button does that, and
    /// gives what the mouse has selected: from where to where, or none when it only hovers. `high`
    /// is the height of a row.
    pub(super) fn drag(&mut self, high: f32) -> ([[f32; 2]; 2], Hold) {
        match self.dragging {
            Dragging::Scroll | Dragging::ScrollRight => {
                let ([_, now], [_, before]) = (self.mouse, &mut self.pressed_at);
                self.scroll += (now - *before) / high;
                *before = now;
                while self.scroll > self.rows_of(self.bottom) {
                    if self.bottom <= self.first {
                        self.scroll = self.rows_of(self.bottom);
                        break;
                    }
                    self.scroll -= self.rows_of(self.bottom);
                    self.bottom = self.bottom.saturating_sub(1);
                }
                while self.scroll <= 0.0 {
                    if self.bottom >= self.last() {
                        self.scroll = 0.0;
                        break;
                    }
                    self.bottom = self.bottom.saturating_add(1);
                    self.scroll += self.rows_of(self.bottom);
                }
                ([self.mouse; 2], Hold::Pressed)
            }
            Dragging::Select | Dragging::Selected | Dragging::Tapped => {
                ([self.pressed_at, self.mouse], Hold::Pressed)
            }
            Dragging::Nothing => ([self.mouse; 2], Hold::Free),
        }
    }

    /// The selection as whole words and links: `None` when nothing is selected.
    fn spanned(&self, reach: Reach) -> Option<(Spot, Spot, Linked)> {
        let (mut start, mut end) = (self.selection.start?, self.selection.end?);
        let line = &self.line(start.place)?.text;
        let glyph = |offset: usize| line.get(offset);
        if start.place == end.place && start.offset.saturating_add(1) == end.offset {
            // One character stands for the word that it is in.
            while let Some(before) = start.offset.checked_sub(1) {
                let Some(glyph) = glyph(before) else { break };
                if WordPart::of(glyph.code) == WordPart::Never {
                    break;
                }
                start.offset = before;
                if glyph.starts_link() {
                    break;
                }
            }
            let mut at = end.offset;
            while let Some(next) = glyph(at) {
                at = at.saturating_add(1);
                match (WordPart::of(next.code), reach) {
                    (WordPart::Between, Reach::Word) => {}
                    (WordPart::Always, _)
                        if !glyph(end.offset).is_some_and(|glyph| glyph.ends_link()) =>
                    {
                        end.offset = at;
                    }
                    _ => break,
                }
            }
        }
        for before in (0..start.offset).rev() {
            let Some(glyph) = glyph(before) else { continue };
            if glyph.starts_link() {
                start.offset = before;
                break;
            }
            if glyph.ends_link() {
                break;
            }
        }
        if !glyph(start.offset).is_some_and(|glyph| glyph.starts_link()) {
            return Some((start, end, Linked::No));
        }
        let last = &self.line(end.place)?.text;
        let rest = last.get(end.offset..).unwrap_or_default();
        if let Some(more) = rest.iter().position(|glyph| glyph.ends_link()) {
            end.offset = end.offset.saturating_add(more).saturating_add(1);
        }
        Some((start, end, Linked::Yes))
    }

    /// `Con_ExpandConsoleSelection`: selects the whole word or link.
    pub(super) fn select_word(&mut self) {
        if let Some((start, end, _)) = self.spanned(Reach::Word) {
            self.selection = Selection {
                start: Some(start),
                end: Some(end),
            };
        }
    }

    /// `Con_CopyConsole`: the selected text (CSM-28.7).
    #[must_use]
    pub fn copy(&self, copied: Copied, encoding: Encoding) -> Option<Vec<u8>> {
        let (start, end, linked) = self.spanned(Reach::Copied)?;
        let encoding = match (copied, linked) {
            (Copied::Link, Linked::No) => return None,
            (Copied::Plain, _) => Encoding::Utf8Forced,
            (Copied::Marked, _) | (Copied::Link, Linked::Yes) => self.encoding(encoding),
        };
        let mut out = Vec::new();
        let mut place = start.place;
        let mut from = start.offset;
        while let Some(line) = self.line(place) {
            let is_last = place == end.place;
            let to = if is_last { end.offset } else { line.text.len() };
            let part = line.text.get(from..to).unwrap_or_default();
            let room = COPY_ROOM.saturating_sub(out.len());
            out.extend(match copied {
                Copied::Plain => shown_text(part, room, encoding),
                Copied::Marked | Copied::Link => marked_text(part, room, encoding),
            });
            if is_last || room <= 2 {
                break;
            }
            let Some(next) = self.newer(place) else { break };
            out.push(b'\n');
            place = next;
            from = 0;
        }
        Some(out)
    }

    /// The left button goes down on the text at `now`, for a selection. With `extends` the
    /// selection goes on from where it last started.
    pub(super) fn start_selection(&mut self, now: f64, extends: Extends) -> Clicks {
        let before = core::mem::replace(&mut self.pressed_at, self.mouse);
        let is_near = self
            .mouse
            .iter()
            .zip(before)
            .all(|(now, before)| (now - before).abs() <= DOUBLE_CLICK_ROOM);
        let is_soon = self
            .pressed_when
            .is_some_and(|then| now < then + CLICK_SECONDS);
        if is_near && is_soon {
            self.dragging = Dragging::Nothing;
            self.select_word();
            self.keeps_selection = true;
            return Clicks::Two;
        }
        self.pressed_when = Some(now);
        self.dragging = Dragging::Select;
        self.keeps_selection = false;
        match extends {
            Extends::No => {}
            Extends::Yes => self.pressed_at = before,
        }
        Clicks::One
    }

    /// A button goes down and moves the text from now on.
    pub(super) const fn start_scroll(&mut self, dragging: Dragging) {
        self.pressed_at = self.mouse;
        self.dragging = dragging;
    }

    /// The left button comes up after a selection.
    pub(super) fn end_selection(&mut self, now: f64) {
        let is_soon = self
            .pressed_when
            .is_some_and(|then| now < then + CLICK_SECONDS);
        self.dragging = if is_soon && self.is_still() {
            Dragging::Tapped
        } else {
            Dragging::Selected
        };
    }

    /// Whether the mouse has not moved since its button went down.
    pub(super) fn is_still(&self) -> bool {
        let pairs = self.mouse.iter().zip(self.pressed_at);
        pairs
            .into_iter()
            .all(|(now, then)| (now - then).abs() < CLICK_ROOM)
    }
}

/// Whether the bottom of what is shown is the last line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Depth {
    Last,
    Back,
}

/// Whether a button of the mouse is held over a console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hold {
    Free,
    Pressed,
}

/// Whether a click goes on with the selection that there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Extends {
    Yes,
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Clicks {
    One,
    Two,
}

/// How far one character stands for the word around it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Also past a full stop, as a double click has it.
    Word,
    Copied,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Linked {
    Yes,
    No,
}

/// All the consoles of a client, in the order that they were made.
#[derive(Clone, Debug, PartialEq)]
pub struct Consoles {
    all: Vec<Console>,
    main: ConsoleId,
    /// `con_current`: the one that the client shows. Without one it is the main one.
    current: Option<ConsoleId>,
    made: u32,
    /// The text that is typed at the main one.
    pub input: InputLine,
}

impl Default for Consoles {
    fn default() -> Self {
        let mut consoles = Self {
            all: Vec::new(),
            main: ConsoleId::default(),
            current: None,
            made: 0,
            input: InputLine::default(),
        };
        consoles.main_mut();
        consoles
    }
}

impl Consoles {
    /// The name that programs have for the console that is shown, and for the first one.
    const CURRENT: &[u8] = b"current";
    const FIRST: &[u8] = b"head";

    fn add(&mut self, name: &[u8]) -> ConsoleId {
        self.made = self.made.saturating_add(1);
        let id = ConsoleId(self.made);
        self.all.push(Console::new(id, name));
        id
    }

    /// `Con_GetMain`: the main console, which is made again after a program has closed it.
    fn main_mut(&mut self) -> Option<&mut Console> {
        if self.get(self.main).is_none() {
            self.main = self.add(b"");
            if let Some(console) = self.get_mut(self.main) {
                console.set_title(b"MAIN");
            }
        }
        self.get_mut(self.main)
    }

    /// Whether what is typed at a console are commands.
    #[must_use]
    pub fn is_main(&self, id: ConsoleId) -> bool {
        id == self.main
    }

    /// Prints on the main console.
    pub fn print(&mut self, text: &[u8], rules: &PrintRules) {
        if let Some(console) = self.main_mut() {
            console.print(text, rules);
        }
    }

    #[must_use]
    pub fn get(&self, id: ConsoleId) -> Option<&Console> {
        self.all.iter().find(|console| console.id == id)
    }

    pub fn get_mut(&mut self, id: ConsoleId) -> Option<&mut Console> {
        self.all.iter_mut().find(|console| console.id == id)
    }

    /// Takes a console out while it is drawn. An empty one keeps its place.
    pub(super) fn take(&mut self, id: ConsoleId) -> Option<Console> {
        let empty = Console::new(id, b"");
        self.get_mut(id)
            .map(|console| core::mem::replace(console, empty))
    }

    pub(super) fn put_back(&mut self, console: Console) {
        if let Some(place) = self.get_mut(console.id) {
            *place = console;
        }
    }

    /// `con_current`.
    #[must_use]
    pub fn current(&self) -> ConsoleId {
        self.current.unwrap_or(self.main)
    }

    /// `Con_FindConsole` (CSM-28.1).
    #[must_use]
    pub fn named(&self, name: &[u8]) -> Option<ConsoleId> {
        match name {
            Self::CURRENT => Some(self.current()),
            Self::FIRST => self.all.first().map(Console::id),
            _ => {
                let found = self.all.iter().find(|console| console.name == name);
                found.map(Console::id)
            }
        }
    }

    /// The console `name`, which is made when there is none.
    pub fn named_or_new(&mut self, name: &[u8]) -> ConsoleId {
        self.named(name).unwrap_or_else(|| self.add(name))
    }

    /// The console after one.
    #[must_use]
    pub fn next(&self, id: ConsoleId) -> Option<&Console> {
        let mut after = self.all.iter().skip_while(|console| console.id != id);
        after.nth(1)
    }

    /// `Con_Destroy`.
    pub fn close(&mut self, id: ConsoleId) {
        self.all.retain(|console| console.id != id);
        if self.current == Some(id) {
            self.current = self.all.first().map(Console::id);
        }
    }

    /// `Con_CycleConsole`: shows the next console that is not hidden.
    pub fn cycle(&mut self) {
        let from = self.current();
        let place = self.all.iter().position(|console| console.id == from);
        let (before, rest) = self
            .all
            .split_at_checked(place.unwrap_or(0))
            .unwrap_or_default();
        let mut others = rest.iter().skip(1).chain(before).chain(rest.first());
        let next = others.find(|console| !console.is_hidden);
        self.current = next.map(Console::id);
    }
}

#[cfg(test)]
mod tests;
