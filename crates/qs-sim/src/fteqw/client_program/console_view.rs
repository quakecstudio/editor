// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/console.c, Con_DrawInput, Con_DrawImageClip, Con_DrawConsoleLines, Con_DrawOneConsole
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_SubConDraw

//! How a console is drawn, and which of its text the mouse is over (CSM-28.5).

use core::ops::Range;
use std::rc::Rc;

use qc_builtins::fte::funstring::{Drawn, Glyph, Ink, Marks, drawn};
use qc_builtins::fte::info::value_for_key;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_bytes::unicode::{Encoding, Markup, unicode_encode};
use qs_units::Vec3;

use super::pictures::{Paint, WHOLE};
use super::side::Clipboard;
use super::text::{Layout, WHITE, is_shown};
use crate::builtins::PARM3;
use crate::fteqw::consoles::{
    Align, Console, ConsoleId, Copied, Depth, Dragging, Hold, Line, Place, Selection, Spot,
};
use crate::fteqw::keys::KeyNumber;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// The character that the cursor is, one of Quake's own.
const CURSOR: Drawn = Drawn::plain(0xe00b);
/// The room for the line that is typed.
const INPUT_ROOM: usize = 2048;
/// The shades of a selection, and of the line under a link.
const SELECTED: Vec3 = Vec3::new(0.1, 0.1, 0.3);
const UNDERLINE: Vec3 = Vec3::new(0.3, 0.3, 0.3);

/// `selactive`: what the mouse has to do with the text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pointing {
    Nowhere,
    /// The selection stays as it is, and in the last case the rows go on that are in it.
    Kept,
    KeptInside,
    /// The button is held.
    Dragging,
    /// It is not, and the text under the mouse is sought.
    Hovering,
    OverLink,
}

/// The mouse over a console: where a selection starts and ends, in pixels.
#[derive(Clone, Copy)]
struct Pointer {
    pointing: Pointing,
    from: [i32; 2],
    to: [i32; 2],
}

/// A console that is being drawn.
struct Page {
    console: Console,
    layout: Layout,
    left: i32,
    right: i32,
}

/// A row of a line: which characters it has, and where it is.
struct Row<'l> {
    place: Place,
    text: &'l [Drawn],
    shown: Range<usize>,
    /// Where its text starts, from the left of the console.
    indent: i32,
    y: i32,
}

/// The picture that a line starts with.
struct Picture {
    name: Vec<u8>,
    width: f32,
    height: f32,
}

/// A number of pixels as C makes it, without its fraction.
fn moved(from: i32, by: f32) -> i32 {
    float_to_int(int_to_float(from) + by)
}

impl Pointer {
    /// The mouse over the lines from `top` to `y`: a selection from its upper end to its lower.
    fn over(mut self, (left, right): (i32, i32), (top, y): (i32, i32)) -> Self {
        if matches!(self.pointing, Pointing::Kept | Pointing::KeptInside) {
            return self;
        }
        if self.pointing == Pointing::Nowhere {
            self.pointing = Pointing::Hovering;
        }
        let ([from_x, from_y], [to_x, to_y]) = (self.from, self.to);
        let is_outside = from_x < left && to_x < left
            || from_x > right && to_x > right
            || from_y < top && to_y < top
            || from_y > y && to_y > y;
        if is_outside {
            self.pointing = Pointing::Nowhere;
            return self;
        }
        let ends = [self.from, self.to].map(|[x, down]| [x.max(left), down.min(y)]);
        [self.from, self.to] = ends;
        if to_y.min(y) <= from_y.min(y) {
            core::mem::swap(&mut self.from, &mut self.to);
        }
        self
    }
}

impl MapCall<'_, '_, '_> {
    /// `PF_SubConDraw` (CSM-28.5).
    pub(super) fn con_draw(&mut self) -> Result<(), RunError> {
        let id = self.console()?;
        let (corner, size) = (self.point(1)?, self.point(2)?);
        let height = self.number_of(PARM3)?;
        let Some(id) = id else {
            return Ok(());
        };
        self.world().draw_console(id, (corner, size), height)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `Con_DrawOneConsole`.
    fn draw_console(
        &mut self,
        id: ConsoleId,
        (corner, size): (Vec3, Vec3),
        height: f32,
    ) -> Result<(), RunError> {
        let scale = self.named_global_vector("drawfontscale");
        let font = self.chosen_font(scale.map_or(height, |scale| height * scale.y()));
        let screen = self.side().frame.screen;
        let far = corner + size;
        let [left, top] = screen.to_pixels([corner.x(), corner.y()]);
        let [right, bottom] = screen.to_pixels([far.x(), far.y()]);
        let is_shown = self.is_console_shown(id);
        let Some(console) = self.side().frame.consoles.take(id) else {
            return Ok(());
        };
        let mut page = Page {
            console,
            layout: Layout::unscaled(Rc::new(font), screen),
            left,
            right,
        };
        let mut pointer = Pointer {
            pointing: Pointing::Nowhere,
            from: [0; 2],
            to: [0; 2],
        };
        // The client moves the mouse itself over the console that it shows.
        if !is_shown {
            let [_, row] = page.layout.unit([0.0, int_to_float(page.row())]);
            let (ends, hold) = page.console.drag(row);
            let selection = page.console.selection;
            if page.console.keeps_selection && selection.start.is_some() && selection.end.is_some()
            {
                pointer.pointing = Pointing::Kept;
            } else {
                page.console.selection = Selection::default();
                pointer.pointing = match hold {
                    Hold::Pressed => Pointing::Dragging,
                    Hold::Free => Pointing::Nowhere,
                };
                [pointer.from, pointer.to] = ends.map(|end| {
                    let [x, y] = screen.to_pixels(end);
                    [x.saturating_add(left), y.saturating_add(top)]
                });
            }
        }
        let is_main = self.side().frame.consoles.is_main(id);
        let above = if is_main {
            self.draw_input(&mut page, bottom, pointer)
        } else {
            self.draw_footer(&mut page, bottom, pointer)
        };
        let (first, scroll, _) = page.console.bottom();
        self.draw_lines(&mut page, (first, scroll), (top, above), pointer);
        let Page {
            console, layout, ..
        } = page;
        self.show_text(layout, &WHITE);
        self.side().frame.consoles.put_back(console);
        self.finish_selection(id)
    }

    /// The button came up since the last drawing, which has found what is selected.
    fn finish_selection(&mut self, id: ConsoleId) -> Result<(), RunError> {
        let encoding = self.console_encoding();
        let keys = &self.side().frame.keys;
        let shift = keys.is_down(KeyNumber::LEFT_SHIFT) || keys.is_down(KeyNumber::RIGHT_SHIFT);
        let Some(console) = self.console_mut(id) else {
            return Ok(());
        };
        let keeps = match console.dragging {
            Dragging::Selected => true,
            Dragging::Tapped => false,
            Dragging::Nothing | Dragging::Scroll | Dragging::ScrollRight | Dragging::Select => {
                return Ok(());
            }
        };
        console.dragging = Dragging::Nothing;
        let Some(start) = console.selection.start else {
            return Ok(());
        };
        console.keeps_selection = keeps;
        let is_one = console.selection.end.is_some_and(|end| {
            end.place == start.place && end.offset <= start.offset.saturating_add(1)
        });
        if !is_one {
            let text = console.copy(Copied::Plain, encoding);
            let copied = text.map(|text| (Clipboard::Selected, text));
            self.side().asked.copied.extend(copied);
        } else if !shift && let Some(link) = console.copy(Copied::Link, encoding) {
            self.follow_link(id, &link)?;
        }
        Ok(())
    }

    /// Where each glyph of a row ends, when the first starts at `x`.
    fn ends_of(&mut self, layout: &Layout, x: i32, glyphs: &[Drawn]) -> Vec<i32> {
        let glyphs = glyphs.iter();
        let ends = glyphs.scan(x, |x, glyph| {
            *x = self.end_of(&layout.font, *x, *glyph);
            Some(*x)
        });
        ends.collect()
    }

    fn draw_footer(&mut self, page: &mut Page, y: i32, pointer: Pointer) -> i32 {
        match page.console.last_footer() {
            Some(footer) => self.draw_lines(page, (footer, 0.0), (0, y), pointer),
            None => y,
        }
    }

    /// `Con_DrawConsoleLines`: draws lines from the bottom, at `y`, up to `top`. Of the first one
    /// `scroll` rows are out of sight. Gives where the highest one is.
    fn draw_lines(
        &mut self,
        page: &mut Page,
        (first, scroll): (Place, f32),
        (top, mut y): (i32, i32),
        pointer: Pointer,
    ) -> i32 {
        let high = page.row();
        let row = int_to_float(high);
        let mut hidden = scroll * row;
        let is_log = matches!(first, Place::Log(_));
        let depth = page.console.bottom().2;
        if is_log && depth == Depth::Back {
            y = y.saturating_sub(high);
            self.draw_arrows(page, y);
            if hidden != 0.0 {
                y = y.saturating_sub(high);
                hidden += 2.0 * row;
            }
        }
        y = moved(y, hidden);
        let mut pointer = pointer.over((page.left, page.right), (top, y));
        let mut next = Some(first);
        if is_log && depth == Depth::Last {
            let is_empty = |line: &Line| line.text.is_empty();
            if page.console.line(first).is_some_and(is_empty) {
                next = page.console.older(first);
            }
        }
        while let Some(place) = next {
            let Some(line) = page.console.line(place).cloned() else {
                break;
            };
            let picture = self.picture_of(page, &line.text);
            let (width, mut height) = picture
                .as_ref()
                .map_or((0.0, 0.0), |picture| (picture.width, picture.height));
            let rows = self.rows_of(page, &line.text, picture.as_ref());
            let mut count = i32::try_from(rows.len()).unwrap_or(i32::MAX);
            if let Some(picture) = picture {
                let mut text = int_to_float(count.saturating_mul(high));
                let bottom = int_to_float(y) - hidden + row;
                if text > height {
                    text = int_to_float(float_to_int(height + (text - height) / 2.0));
                    self.draw_picture(page, picture, (int_to_float(y) - text, bottom));
                    height = 0.0;
                } else {
                    self.draw_picture(page, picture, (int_to_float(y) - height, bottom));
                    height -= text;
                    y = moved(y, -height / 2.0);
                    if hidden != 0.0 {
                        hidden -= height / 2.0;
                    }
                }
                count = float_to_int(((text + height) / row).ceil());
            }
            page.console.set_rows(place, count);
            for shown in rows.into_iter().rev() {
                y = y.saturating_sub(high);
                if hidden != 0.0 {
                    hidden -= row;
                    if hidden >= 0.0 {
                        continue;
                    }
                    hidden = 0.0;
                }
                if top != 0 && y < top {
                    break;
                }
                let row = Row {
                    place,
                    text: &line.text,
                    shown,
                    indent: float_to_int(width),
                    y,
                };
                self.draw_row(page, &row, line.align, &mut pointer);
            }
            y = moved(y, -height / 2.0);
            if hidden != 0.0 {
                hidden -= height / 2.0;
            }
            if y < top {
                break;
            }
            next = page.console.older(place);
        }
        y
    }

    /// The marks that say that there is text below.
    fn draw_arrows(&mut self, page: &mut Page, y: i32) {
        /// How many of its widths apart they are.
        const APART: i32 = 4;
        let arrow = Drawn::plain(u32::from(b'^'));
        let width = self.glyph_width(&page.layout.font, arrow);
        let step = width.saturating_mul(APART).max(1);
        let mut x = page.left;
        while x < page.right {
            page.put(arrow, x, y);
            x = x.saturating_add(step);
        }
    }

    /// The rows that a line is broken into. An empty line has one, unless a picture is there.
    fn rows_of(
        &mut self,
        page: &Page,
        text: &[Drawn],
        picture: Option<&Picture>,
    ) -> Vec<Range<usize>> {
        const MOST: usize = 64;
        let width = int_to_float(page.right.saturating_sub(page.left));
        let width = width - picture.map_or(0.0, |picture| picture.width);
        let rows = self.lines_of(&page.layout.font, text, float_to_int(width));
        let rows = rows.into_iter().take(MOST).map(|(start, end)| start..end);
        let mut rows: Vec<_> = rows.collect();
        if rows.is_empty() && picture.is_none() {
            rows.push(0..0);
        }
        rows
    }

    /// The picture of a line that starts with a link without a text, `^[\img\name^]`.
    fn picture_of(&mut self, page: &Page, line: &[Drawn]) -> Option<Picture> {
        /// The room for the keys of the link, less the end of the text.
        const ROOM: usize = 255;
        /// The size of a picture that is not there yet, and the height of a row at which a
        /// picture has its own size.
        const UNKNOWN: f32 = 64.0;
        const PLAIN_ROW: f32 = 8.0;
        let [first, slash, ..] = line else {
            return None;
        };
        if !first.starts_link() || slash.code != u32::from(b'\\') {
            return None;
        }
        let end = line.iter().position(|glyph| glyph.ends_link())?;
        let encoding = self.console_encoding();
        let mut about = Vec::new();
        for glyph in line.get(1..end).unwrap_or_default() {
            let room = ROOM.saturating_sub(about.len());
            about
                .extend(unicode_encode(glyph.code, room, encoding, Markup::On).unwrap_or_default());
        }
        let mut name = value_for_key(&about, b"img");
        if name.is_empty() {
            return None;
        }
        let known = self.picture_size(&name);
        let size = known.filter(|size| size.iter().all(|side| *side > 0));
        let [across, down] = size.map_or([UNKNOWN; 2], |size| size.map(int_to_float));
        let number = |key: &[u8]| {
            let value = value_for_key(&about, key);
            (!value.is_empty()).then(|| c_atof(&value))
        };
        let given = |key: &[u8]| number(key).filter(|side| *side >= 0.0);
        let (mut width, mut height) = if let Some(longest) = number(b"s") {
            if size.is_none() {
                (UNKNOWN, UNKNOWN)
            } else if across > down {
                (longest, longest * down / across)
            } else {
                (longest * across / down, longest)
            }
        } else {
            match (given(b"w"), given(b"h")) {
                (Some(width), Some(height)) => (width, height),
                (Some(width), None) => (width, width * down / across),
                (None, Some(height)) => (height * across / down, height),
                (None, None) if size.is_none() => (UNKNOWN, UNKNOWN),
                (None, None) => {
                    let screen = self.side().frame.screen;
                    let [x, y] = screen.to_pixels([across, down]);
                    (int_to_float(x), int_to_float(y))
                }
            }
        };
        let scale = int_to_float(page.row()) / PLAIN_ROW;
        width *= scale;
        height *= scale;
        let room = int_to_float(page.right.saturating_sub(page.left));
        if width >= room {
            height *= room / width;
            width = room;
        }
        if known.is_none() {
            let instead = value_for_key(&about, b"fbimg");
            if !instead.is_empty() {
                name = instead;
            }
        }
        Some(Picture {
            name,
            width,
            height,
        })
    }

    /// `Con_DrawImageClip`: draws the part of a picture that is above `bottom`.
    fn draw_picture(&mut self, page: &Page, picture: Picture, (top, bottom): (f32, f32)) {
        let Picture {
            name,
            width,
            height,
        } = picture;
        let shown = (bottom - top).min(height);
        if shown <= 0.0 {
            return;
        }
        let corner = page.at([int_to_float(page.left), top]);
        let size = page.at([width, shown]);
        let part = (Vec3::ZERO, Vec3::new(1.0, shown / height, 0.0));
        let part = if shown < height { part } else { WHOLE };
        self.picture((corner, size), (name, part), &WHITE);
    }

    fn draw_row(&mut self, page: &mut Page, row: &Row<'_>, align: Align, pointer: &mut Pointer) {
        let glyphs = row.text.get(row.shown.clone()).unwrap_or_default();
        let room = page.right.saturating_sub(page.left);
        let left_over = |width: i32| match align {
            Align::Left => 0,
            Align::Centre => room.saturating_sub(width).checked_div(2).unwrap_or(0),
        };
        let mut ends = self.ends_of(&page.layout, row.indent, glyphs);
        // An empty row shows a selection as a space.
        let width = ends.last().copied().unwrap_or(row.indent);
        let width = if width == row.indent {
            self.end_of(&page.layout.font, width, Drawn::plain(u32::from(b' ')))
        } else {
            width
        };
        let left = page.left.saturating_add(left_over(width));
        ends.insert(0, row.indent);
        let spot = |x: i32| {
            // The first character that ends past `x`.
            let mut ends = ends.iter().skip(1);
            ends.position(|end| end.saturating_add(left) > x)
        };
        let place_of = |offset: usize| {
            let within = offset.saturating_sub(row.shown.start);
            let end = ends.get(within).or_else(|| ends.last());
            end.map_or(left, |end| end.saturating_add(left))
        };
        let shade = match pointer.pointing {
            Pointing::Nowhere => None,
            Pointing::Kept | Pointing::KeptInside => {
                let selection = page.console.selection;
                let start = selection.start.filter(|spot| spot.place == row.place);
                let end = selection.end.filter(|spot| spot.place == row.place);
                let is_in = pointer.pointing == Pointing::KeptInside;
                let shown = is_in || start.is_some() || end.is_some();
                shown.then(|| {
                    let mut to = left.saturating_add(width);
                    let mut from = left.saturating_add(row.indent);
                    if let Some(end) = end {
                        pointer.pointing = Pointing::KeptInside;
                        to = place_of(end.offset);
                    }
                    if let Some(start) = start {
                        from = place_of(start.offset);
                        if row.shown.start <= start.offset {
                            pointer.pointing = Pointing::Nowhere;
                        }
                    }
                    (from, to)
                })
            }
            Pointing::Dragging | Pointing::Hovering | Pointing::OverLink => {
                let ([mut from_x, from_y], [mut to_x, to_y]) = (pointer.from, pointer.to);
                let below = row.y.saturating_add(page.row());
                let is_in = below >= from_y && row.y < to_y;
                let (starts, stops) = (row.y < from_y, below >= to_y);
                if is_in && starts && stops && to_x < from_x {
                    core::mem::swap(&mut from_x, &mut to_x);
                    (pointer.from, pointer.to) = ([from_x, from_y], [to_x, to_y]);
                }
                is_in.then(|| {
                    let mut to = left.saturating_add(width);
                    let mut from = left.saturating_add(row.indent);
                    let spot_at = |within: usize| Spot {
                        place: row.place,
                        offset: row.shown.start.saturating_add(within),
                    };
                    if stops {
                        let last = spot(to_x).map_or(glyphs.len(), |at| at.saturating_add(1));
                        let end = spot_at(last);
                        to = place_of(end.offset);
                        page.console.selection.end = Some(end);
                    }
                    if starts {
                        let mut start = spot_at(spot(from_x).unwrap_or(glyphs.len()));
                        from = place_of(start.offset);
                        let link = if pointer.pointing == Pointing::Hovering {
                            link_before(row.text, start.offset)
                        } else {
                            None
                        };
                        if let Some(link) = link {
                            pointer.pointing = Pointing::OverLink;
                            start.offset = link;
                            if let Some(end) = &mut page.console.selection.end
                                && end.place == row.place
                            {
                                let rest = row.text.get(link..).unwrap_or_default();
                                if let Some(more) = rest.iter().position(|glyph| glyph.ends_link())
                                {
                                    end.offset = link.saturating_add(more);
                                }
                                from = place_of(link);
                                to = place_of(end.offset);
                            }
                        }
                        page.console.selection.start = Some(start);
                    }
                    (from, to)
                })
            }
        };
        if let Some(span) = shade {
            self.shade(page, span, row.y, pointer.pointing);
        }
        let text_width = self.width_of(&page.layout.font, glyphs);
        let x = page.left.saturating_add(row.indent);
        let x = x.saturating_add(left_over(text_width));
        self.put_row(&mut page.layout, glyphs, [x, row.y]);
    }

    /// Colours what is selected, or underlines the link that the mouse is over.
    fn shade(&mut self, page: &Page, (from, to): (i32, i32), y: i32, pointing: Pointing) {
        const THICK: i32 = 2;
        let high = page.row();
        let (color, top, height) = match pointing {
            Pointing::Hovering => return,
            Pointing::OverLink => {
                let top = y.saturating_add(high).saturating_sub(THICK);
                (UNDERLINE, top, THICK)
            }
            Pointing::Nowhere | Pointing::Kept | Pointing::KeptInside | Pointing::Dragging => {
                (SELECTED, y, high)
            }
        };
        let (from, to) = (from.min(to), from.max(to));
        if from == to {
            return;
        }
        let corner = page.at([from, top].map(int_to_float));
        let size = page.at([to.saturating_sub(from), height].map(int_to_float));
        self.fill((corner, size), &Paint { color, ..WHITE });
    }

    /// `Con_DrawInput` of the console where the player types: the line, then what the engine says
    /// about it above. Gives where the text above starts.
    fn draw_input(&mut self, page: &mut Page, bottom: i32, pointer: Pointer) -> i32 {
        let y = bottom.saturating_sub(page.row());
        if !page.console.has_keys {
            return y;
        }
        let (line, cursor) = self.typed_line();
        let widths: Vec<i32> = line
            .iter()
            .map(|glyph| self.shown_width(&page.layout, *glyph))
            .collect();
        let sum = |widths: Option<&[i32]>| {
            let widths = widths.unwrap_or_default().iter();
            widths.fold(0, |sum: i32, width| sum.saturating_add(*width))
        };
        let before = sum(widths.get(..cursor));
        let after = sum(widths.get(cursor..));
        // The cursor is in the middle, unless the text does not reach one of the edges.
        let middle = page
            .right
            .saturating_sub(page.left)
            .div_euclid(2)
            .saturating_add(page.left);
        let cursor_width = self.shown_width(&page.layout, CURSOR);
        let place = page.right.saturating_sub(after);
        let x = middle
            .max(place.saturating_sub(cursor_width))
            .min(before.saturating_add(page.left));
        let mut at = x.saturating_sub(before);
        let blinks = is_shown(self.side().frame.now);
        for (number, (glyph, width)) in line.iter().zip(&widths).enumerate() {
            if !glyph.is_hidden() && !(blinks && number == cursor) {
                page.put(*glyph, at, y);
            }
            at = at.saturating_add(*width);
        }
        if blinks {
            page.put(CURSOR, x, y);
        }
        let y = self.draw_footer(page, y, pointer);
        page.console.completion = self.possible_commands();
        if page.console.completion.is_some() {
            self.draw_lines(page, (Place::Completion, 0.0), (0, y), pointer)
        } else {
            y
        }
    }

    /// `Font_CharWidth`.
    fn shown_width(&mut self, layout: &Layout, glyph: Drawn) -> i32 {
        if glyph.is_hidden() {
            0
        } else {
            self.glyph_width(&layout.font, glyph)
        }
    }

    /// The typed line as it is drawn, and which glyph the cursor is on (CSM-28.8).
    fn typed_line(&mut self) -> (Vec<Drawn>, usize) {
        const PROMPT: &[u8] = b"]";
        let input = &self.side().frame.consoles.input;
        let text = input.text().to_vec();
        let parse = |text: &[u8]| {
            let room = INPUT_ROOM.saturating_sub(PROMPT.len()).saturating_sub(1);
            drawn(&Glyph::PLAIN.parse(text, room, Marks::Keep, Encoding::Utf8Forced))
        };
        let before = text.get(..input.cursor()).unwrap_or_default();
        let mut line = parse(&text);
        let cursor = parse(before).len().min(line.len());
        reveal_link(&mut line, cursor);
        if self.setting_named("con_showcompletion", 1.0) != 0.0 && !text.is_empty() && text != b"/"
        {
            self.show_completion(&text, &mut line, cursor);
        }
        let prompt = Glyph::PLAIN.parse(PROMPT, INPUT_ROOM, Marks::Read, Encoding::Utf8Forced);
        let mut all = drawn(&prompt);
        let cursor = cursor.saturating_add(all.len());
        all.append(&mut line);
        (all, cursor)
    }

    /// Colours the command on the line, and shows the rest of the one that it may become.
    fn show_completion(&mut self, text: &[u8], line: &mut Vec<Drawn>, cursor: usize) {
        /// Only a shorter command is shown.
        const ROOM: usize = 256;
        /// `cl_chatmode` when a line that starts with a command is one.
        const BY_ITS_WORDS: i32 = 2;
        let mode = self.chat_mode();
        let has_slash = text.starts_with(b"/");
        if mode != 0 && (has_slash || mode == BY_ITS_WORDS && self.is_command(text)) {
            let word = line
                .iter_mut()
                .take_while(|glyph| glyph.code > u32::from(b' '));
            for glyph in word {
                *glyph = glyph.in_ink(Ink::Yellow);
            }
        }
        if cursor < line.len() {
            return;
        }
        let command = text.strip_prefix(b"/").unwrap_or(text);
        let chosen = self
            .side()
            .frame
            .consoles
            .input
            .matched
            .max(1)
            .saturating_sub(1);
        let found = self.completions(command).found.into_iter().nth(chosen);
        let Some(found) = found.filter(|found| found.text.len() < ROOM) else {
            return;
        };
        let rest = found.text.get(command.len()..).unwrap_or_default();
        line.extend(
            rest.iter()
                .map(|byte| Drawn::plain(u32::from(*byte)).in_ink(Ink::Green)),
        );
    }

    /// The commands that the line may become, as links in one line.
    fn possible_commands(&mut self) -> Option<Line> {
        let matched = self.side().frame.consoles.input.matched;
        if matched == 0 || self.setting_named("con_displaypossibilities", 1.0) == 0.0 {
            return None;
        }
        let text = self.side().frame.consoles.input.text().to_vec();
        let completions = self.completions(text.strip_prefix(b"/").unwrap_or(&text));
        let encoding = self.console_encoding();
        let parse = |ink: Ink, text: &[u8]| {
            drawn(&Glyph::inked(ink).parse(text, INPUT_ROOM, Marks::Keep, encoding))
        };
        let mut line = Vec::new();
        for (number, found) in (1..).zip(&completions.found) {
            let color: &[u8] = if number == matched { b"3" } else { b"2" };
            let link = [b"^[^", color, b"/", &found.text, b"^]\t"].concat();
            line.extend(parse(Ink::Green, &link));
        }
        if completions.more > 0 {
            let more = format!("{} MORE", completions.more);
            line.extend(parse(Ink::White, more.as_bytes()));
        }
        (!line.is_empty()).then(|| Line {
            text: line,
            ..Line::default()
        })
    }
}

impl Page {
    /// The height of a row, in pixels.
    fn row(&self) -> i32 {
        self.layout.font.height
    }

    /// From pixels to the units that pictures are drawn in.
    fn at(&self, pixels: [f32; 2]) -> Vec3 {
        let [x, y] = self.layout.unit(pixels);
        Vec3::new(x, y, 0.0)
    }

    fn put(&mut self, glyph: Drawn, x: i32, y: i32) {
        self.layout.put(glyph, [x, y].map(int_to_float));
    }
}

/// The start of the link that the character at `offset` is in.
fn link_before(line: &[Drawn], offset: usize) -> Option<usize> {
    let before = line.get(..offset).unwrap_or_default();
    let mark = before
        .iter()
        .rposition(|glyph| glyph.starts_link() || glyph.ends_link())?;
    line.get(mark)?.starts_link().then_some(mark)
}

/// Shows all of the link that the cursor is inside.
fn reveal_link(line: &mut [Drawn], cursor: usize) {
    let is_before_link = line
        .get(cursor.saturating_add(1))
        .is_some_and(|next| next.starts_link());
    let is_inside = line
        .get(cursor)
        .is_some_and(|glyph| glyph.is_hidden() && glyph.code != u32::from(b'^'));
    if !is_inside || is_before_link {
        return;
    }
    let Some((before, after)) = line.split_at_mut_checked(cursor) else {
        return;
    };
    for glyph in after {
        if glyph.starts_link() {
            break;
        }
        let is_end = glyph.ends_link();
        *glyph = glyph.revealed();
        if is_end {
            break;
        }
    }
    let mut before = before.iter_mut().rev();
    while let Some(glyph) = before.next() {
        if glyph.ends_link() {
            break;
        }
        let is_start = glyph.starts_link();
        *glyph = glyph.revealed();
        if is_start {
            // The `^` of the `^[` is shown too.
            if let Some(mark) = before.next() {
                *mark = mark.revealed();
            }
            break;
        }
    }
}
