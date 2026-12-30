// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PR_CL_ChooseFont, PR_CL_BeginString, PR_findnamedfont, PR_findunusedfont, PF_CL_findfont, PF_CL_loadfont, PF_CL_DrawTextField, PF_CL_drawcolouredstring, PF_CL_stringwidth, PF_CL_drawcharacter, PF_CL_drawrawstring
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_screen.c, SCR_DrawCenterString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/m_items.c, Draw_ApproxTextBox
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadFont, Font_BeginString, Font_BeginScaledString, Font_CharEndCoord, Font_TabWidth, Font_LineBreaks, Font_LineWidth, Font_LineScaleWidth, Font_CharAt, Font_DrawScaleChar

//! The text that a program draws on the screen, and the fonts that it has (CSM-22).

use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_builtins::fte::funstring::{Drawn, Glyph, Marks, drawn};
use qc_builtins::fte::parse::{Escapes, Words};
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_bytes::unicode::{Encoding, unicode_decode};
use qs_units::Vec3;

use super::frame::Screen;
use super::pictures::{Paint, WHOLE};
use super::polygons::Mixing;
use super::scene::Drawing;
use crate::HALF;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;
use crate::spawn::{c_atof, c_atoi};

/// `FONT_SLOTS` and `FONT_SIZES`: how many fonts there are, and the sizes of each.
const SLOTS: usize = 32;
const SIZES: usize = 16;
/// The longest name of a font and of its file, without the end of the text.
const LONGEST_NAME: usize = 15;
const LONGEST_FACE: usize = 127;
/// The size of a character when nothing says another.
pub(super) const PLAIN_SIZE: f32 = 8.0;
/// How many characters a line of text has room for, and a field of it.
const LINE_ROOM: usize = 2048;
const FIELD_ROOM: usize = 16384;
/// The first of Quake's own characters.
const QUAKES: i32 = 0xe000;

/// A font at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    /// The files that the font is read from, empty for the client's own.
    pub face: Vec<u8>,
    /// How high a character is, in pixels.
    pub height: i32,
    /// What its size is multiplied by when it is drawn.
    pub scale: f32,
    /// How many pixels wide the line around each character is.
    pub outline: i32,
}

impl Font {
    /// The highest font there is.
    const HIGHEST: i32 = 128;

    /// `Font_LoadFont`: the height is given in the units that pictures are drawn in.
    fn new(slot: &FontSlot, height: i32, screen: &Screen) -> Self {
        let ([_, high], [_, pixels_high]) = (screen.size, screen.pixels);
        let height = float_to_int(int_to_float(height) * pixels_high / high + HALF);
        Self {
            face: slot.face.clone(),
            height: height.clamp(1, Self::HIGHEST),
            scale: slot.scale,
            outline: slot.outline,
        }
    }
}

/// `fontslot`: a font that a program has asked for.
#[derive(Clone, Debug, PartialEq)]
struct FontSlot {
    name: Vec<u8>,
    face: Vec<u8>,
    scale: f32,
    outline: i32,
    sizes: Vec<i32>,
}

impl Default for FontSlot {
    fn default() -> Self {
        Self {
            name: Vec::new(),
            face: Vec::new(),
            scale: 1.0,
            outline: 0,
            sizes: Vec::new(),
        }
    }
}

/// The fonts of a program, by their numbers.
#[derive(Clone, Debug)]
pub(super) struct Fonts([FontSlot; SLOTS]);

impl Default for Fonts {
    fn default() -> Self {
        Self(core::array::from_fn(|_| FontSlot::default()))
    }
}

impl Fonts {
    /// `PR_findnamedfont`.
    fn named(&self, name: &[u8]) -> Option<usize> {
        let mut slots = self.0.iter();
        slots.position(|slot| slot.name.eq_ignore_ascii_case(name))
    }

    fn of_face(&self, face: &[u8]) -> Option<usize> {
        let mut slots = self.0.iter();
        slots.position(|slot| slot.face.eq_ignore_ascii_case(face))
    }

    /// `PR_findunusedfont`: the last one that is free, but never the first of all.
    fn unused(&self) -> Option<usize> {
        let is_free = |slot: &FontSlot| slot.name.is_empty() && slot.face.is_empty();
        (1..SLOTS)
            .rev()
            .find(|number| self.0.get(*number).is_some_and(is_free))
    }

    /// `PR_CL_ChooseFont`: the font of `number` at the size nearest to `height`.
    fn choose(&self, number: i32, height: i32, screen: &Screen) -> Font {
        let slot = usize::try_from(number)
            .ok()
            .and_then(|number| self.0.get(number));
        let sized = slot.and_then(|slot| {
            let sizes = slot.sizes.iter();
            let nearest = sizes.min_by_key(|size| height.saturating_sub(**size).saturating_abs());
            nearest.map(|size| Font::new(slot, *size, screen))
        });
        sized.unwrap_or_else(|| Font::new(&FontSlot::default(), float_to_int(PLAIN_SIZE), screen))
    }
}

/// A character of a text, and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub glyph: Drawn,
    /// Its upper left corner, in the units that pictures are drawn in.
    pub corner: [f32; 2],
}

/// Text on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub font: Rc<Font>,
    /// How large a pixel of the font is, in the units that pictures are drawn in.
    pub scale: [f32; 2],
    /// What the colour of each character is multiplied by, and how solid it is.
    pub color: [f32; 4],
    pub mixing: Mixing,
    pub glyphs: Vec<PlacedGlyph>,
}

/// `curfont`: a text that is being laid out. Its places are in pixels of the screen.
pub(super) struct Layout {
    pub(super) font: Rc<Font>,
    place: [f32; 2],
    /// `curfont_scale`.
    scale: [f32; 2],
    screen: Screen,
    glyphs: Vec<PlacedGlyph>,
}

impl Layout {
    /// From pixels of the screen to the units that pictures are drawn in.
    pub(super) fn unit(&self, of: [f32; 2]) -> [f32; 2] {
        let ([x, y], size, pixels) = (of, self.screen.size, self.screen.pixels);
        let ([width, height], [across, down]) = (size, pixels);
        [x * width / across, y * height / down]
    }

    pub(super) fn put(&mut self, glyph: Drawn, place: [f32; 2]) {
        let corner = self.unit(place);
        self.glyphs.push(PlacedGlyph { glyph, corner });
    }

    /// `Font_BeginString`: a text whose glyphs are drawn at the font's own size.
    pub(super) const fn unscaled(font: Rc<Font>, screen: Screen) -> Self {
        Self {
            font,
            place: [0.0; 2],
            scale: [1.0; 2],
            screen,
            glyphs: Vec::new(),
        }
    }

    fn text(self, paint: &Paint) -> Text {
        Text {
            scale: self.unit(self.scale),
            color: paint.rgba(),
            mixing: paint.mixing,
            font: self.font,
            glyphs: self.glyphs,
        }
    }
}

/// How a field of text is laid out, `CPRINT_`.
struct FieldFlags(i32);

impl FieldFlags {
    const LEFT: i32 = 1;
    const TOP: i32 = 1 << 1;
    const RIGHT: i32 = 1 << 2;
    const BOTTOM: i32 = 1 << 3;
    const PLAQUE: i32 = 1 << 4;
    const NO_WRAP: i32 = 1 << 5;
    const LOW: i32 = 1 << 16;
    const TYPED: i32 = 1 << 18;
    const STAYS: i32 = 1 << 17;

    const fn asks(&self, flag: i32) -> bool {
        self.0 & flag != 0
    }

    /// Where the first of `lines` lines is, each `line` pixels high.
    fn first_line(&self, (top, bottom): (i32, i32), (lines, line): (i32, i32)) -> i32 {
        /// Up to so many lines are a small message, which is above the crosshair.
        const SMALL: i32 = 5;
        const SMALL_SHARE: f64 = 0.35;
        const LOW_SHARE: f64 = 0.65;
        const MIDDLE: f64 = 0.5;
        let left = bottom
            .saturating_sub(top)
            .saturating_sub(line.saturating_mul(lines));
        let share = |share: f64| double_to_int(f64::from(left) * share + f64::from(top));
        if self.asks(Self::TOP) {
            top
        } else if self.asks(Self::BOTTOM) {
            left.saturating_add(top)
        } else if self.asks(Self::LOW) {
            share(LOW_SHARE)
        } else if lines <= SMALL {
            share(SMALL_SHARE)
        } else {
            share(MIDDLE)
        }
    }
}

const fn cut(text: &[u8], length: usize) -> &[u8] {
    match text.split_at_checked(length) {
        Some((kept, _)) => kept,
        None => text,
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that draws text; `None` when it is another's.
    pub(super) fn texts(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CLFindfont => self.findfont(),
            Function::CLLoadfont => self.loadfont(),
            Function::CLDrawTextField => self.drawtextfield(),
            Function::CLDrawcolouredstring => self.drawstring(),
            Function::CLStringwidth => self.stringwidth(),
            Function::CLDrawcharacter => self.drawcharacter(),
            Function::CLDrawrawstring => self.drawrawstring(),
            _ => return None,
        })
    }

    fn findfont(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let found = self.world().side().fonts.named(&name);
        let number = found.map_or(0, |number| number.saturating_add(1));
        self.give(int_to_float(i32::try_from(number).unwrap_or(0)))
    }

    /// `PF_CL_loadfont` (CSM-22.2).
    fn loadfont(&mut self) -> Result<(), RunError> {
        let (name, face) = (self.text(0)?, self.text(1)?);
        let sizes = self.text(2)?;
        let asked = self.optional(PARM3)?.map_or(-1, float_to_int);
        let mut world = self.world();
        let outline = float_to_int(world.setting_named("r_font_postprocess_outline", 0.0));
        let fonts = &mut world.side().fonts;
        let number = usize::try_from(asked)
            .ok()
            .or_else(|| {
                if name.is_empty() {
                    fonts.of_face(&face)
                } else {
                    fonts.named(&name)
                }
            })
            .or_else(|| fonts.unused());
        let Some((number, slot)) =
            number.and_then(|number| Some((number, fonts.0.get_mut(number)?)))
        else {
            return self.give(0.0);
        };
        let is_same = slot.name.eq_ignore_ascii_case(&name)
            && slot.face.eq_ignore_ascii_case(&face)
            && !slot.sizes.is_empty();
        if !is_same {
            *slot = FontSlot {
                name: cut(&name, LONGEST_NAME).to_vec(),
                face: cut(&face, LONGEST_FACE).to_vec(),
                outline,
                ..FontSlot::default()
            };
        }
        let mut at = 0;
        while let Some((word, next)) = Words::Console.next(&sizes, at, Escapes::None) {
            at = next;
            if let Some(scale) = word.strip_prefix(b"scale=") {
                slot.scale = c_atof(scale);
            } else if let Some(outline) = word.strip_prefix(b"outline=") {
                slot.outline = c_atoi(outline);
            } else {
                // `blur=` and `voffset=` are no numbers, so that they are passed over here.
                let size = c_atoi(&word);
                if size == 0 || slot.sizes.contains(&size) {
                    continue;
                }
                if slot.sizes.len() >= SIZES {
                    break;
                }
                slot.sizes.push(size);
            }
        }
        self.give(int_to_float(i32::try_from(number).unwrap_or(0)))
    }

    /// `PF_CL_drawcolouredstring` (CSM-22.3).
    fn drawstring(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let text = self.text(1)?;
        let size = self.point(2)?;
        // Only a call with the flags has a colour.
        let paint = if self.call().argc() > PARM5 {
            Paint {
                color: self.point(PARM3)?,
                alpha: self.number_of(PARM4)?,
                mixing: self.mixing(PARM5)?,
            }
        } else {
            Paint {
                color: Vec3::splat(1.0),
                alpha: self.number_of(PARM3)?,
                mixing: self.mixing(PARM4)?,
            }
        };
        let encoding = self.read(|call| Ok(call.call().encoding()))?;
        let line = drawn(&Glyph::PLAIN.parse(&text, LINE_ROOM, Marks::Read, encoding));
        let mut world = self.world();
        let mut layout = world.begin_text(place, size);
        let [first, mut y] = layout.place;
        let mut x = first;
        for glyph in line {
            if glyph.is_hidden() {
                continue;
            }
            match u8::try_from(glyph.code) {
                Ok(b'\n') => y += int_to_float(layout.font.height),
                Ok(b'\r') => x = first,
                _ => x = world.put_glyph(&mut layout, glyph, [x, y]),
            }
        }
        world.show_text(layout, &paint);
        Ok(())
    }

    /// `PF_CL_stringwidth` (CSM-22.4).
    fn stringwidth(&mut self) -> Result<(), RunError> {
        let text = self.text(0)?;
        let marks = if self.int_of(1)? == 0 {
            Marks::Keep
        } else {
            Marks::Read
        };
        let size = if self.call().argc() > 2 {
            Some(self.point(2)?)
        } else {
            None
        };
        let encoding = self.read(|call| Ok(call.call().encoding()))?;
        let line = drawn(&Glyph::PLAIN.parse(&text, LINE_ROOM, marks, encoding));
        let mut world = self.world();
        let layout = world.begin_text(Vec3::ZERO, size.unwrap_or(Vec3::splat(PLAIN_SIZE)));
        let [scale, _] = layout.scale;
        let width = int_to_float(world.width_of(&layout.font, &line)) * scale;
        let width = if size.is_some() {
            width
        } else {
            width / PLAIN_SIZE
        };
        let [width, _] = layout.unit([width, 0.0]);
        self.give(width)
    }

    fn drawcharacter(&mut self) -> Result<(), RunError> {
        const AS_IT_IS: i32 = 4;
        const PLAIN_TEXT: core::ops::Range<i32> = 32..128;
        let place = self.point(0)?;
        let code = self.int_of(1)?;
        let size = self.point(2)?;
        let (color, alpha) = (self.point(PARM3)?, self.number_of(PARM4)?);
        let flags = self.optional(PARM5)?.map_or(0, float_to_int);
        if code == 0 {
            return self.give(-1.0);
        }
        let encoding = self.read(|call| Ok(call.call().encoding()))?;
        let is_quakes =
            flags & AS_IT_IS == 0 && encoding == Encoding::Quake && !PLAIN_TEXT.contains(&code);
        let code = if is_quakes { code | QUAKES } else { code };
        let paint = Paint {
            color,
            alpha,
            mixing: self.mixing(PARM5)?,
        };
        let glyph = Drawn::plain(code.cast_unsigned());
        self.world().draw_glyphs((place, size), [glyph], &paint);
        self.give(1.0)
    }

    /// `PF_CL_drawrawstring`: text without marks.
    fn drawrawstring(&mut self) -> Result<(), RunError> {
        let place = self.point(0)?;
        let text = self.text(1)?;
        let size = self.point(2)?;
        let paint = Paint {
            color: self.point(PARM3)?,
            alpha: self.number_of(PARM4)?,
            mixing: self.mixing(PARM5)?,
        };
        let encoding = self.read(|call| Ok(call.call().encoding()))?;
        let mut rest = &*text;
        let glyphs = core::iter::from_fn(|| {
            let (code, length) = (!rest.is_empty()).then(|| unicode_decode(rest, encoding))?;
            rest = rest.get(length.max(1)..).unwrap_or_default();
            Some(Drawn::plain(code))
        });
        self.world().draw_glyphs((place, size), glyphs, &paint);
        Ok(())
    }

    /// `PF_CL_DrawTextField` (CSM-22.5).
    fn drawtextfield(&mut self) -> Result<(), RunError> {
        let corner = self.point(0)?.map(whole);
        let size = self.point(1)?.map(whole);
        let flags = FieldFlags(self.int_of(2)?);
        let text = self.text(PARM3)?;
        let encoding = self.read(|call| Ok(call.call().encoding()))?;
        let line = drawn(&Glyph::PLAIN.parse(&text, FIELD_ROOM, Marks::Read, encoding));
        let lines = self.world().text_field((corner, size), &flags, &line);
        self.give(int_to_float(i32::try_from(lines).unwrap_or(0)))
    }
}

/// A number without its fraction.
fn whole(number: f32) -> f32 {
    int_to_float(float_to_int(number))
}

/// Whether something that blinks four times a second is seen at `now`.
pub(super) fn is_shown(now: f64) -> bool {
    const QUARTERS: f64 = 4.0;
    double_to_int(now * QUARTERS) & 1 != 0
}

pub(super) const WHITE: Paint = Paint {
    color: Vec3::new(1.0, 1.0, 1.0),
    alpha: 1.0,
    mixing: Mixing::Shaders,
};

impl ServerCall<'_, '_, '_> {
    /// The font that the program has chosen, at a height.
    pub(super) fn chosen_font(&mut self, height: f32) -> Font {
        let number = self.named_global("drawfont");
        let number = number.map_or(0, |number| float_to_int(number.as_f32()));
        let side = self.side();
        let screen = side.frame.screen;
        side.fonts.choose(number, float_to_int(height), &screen)
    }

    /// `drawfontscale`, when the program has set it.
    pub(super) fn font_scale(&self) -> Option<Vec3> {
        let scale = self.named_global_vector("drawfontscale");
        scale.filter(|scale| scale.x() != 0.0 || scale.y() != 0.0)
    }

    /// `PR_CL_BeginString` and `Font_BeginScaledString`.
    fn begin_text(&mut self, place: Vec3, size: Vec3) -> Layout {
        let size = self.font_scale().map_or(size, |scale| size.mul_each(scale));
        let font = self.chosen_font(size.y());
        let screen = self.side().frame.screen;
        let place = screen.to_pixels([place.x(), place.y()]).map(int_to_float);
        let ([_, high], [_, pixels_high]) = (screen.size, screen.pixels);
        let scaled =
            |size: f32| size * pixels_high / (int_to_float(font.height) * high) * font.scale;
        Layout {
            place,
            scale: [scaled(size.x()), scaled(size.y())],
            screen,
            font: Rc::new(font),
            glyphs: Vec::new(),
        }
    }

    /// `c->advance`: how wide `glyph` is, in pixels of the font.
    pub(super) fn glyph_width(&mut self, font: &Font, glyph: Drawn) -> i32 {
        self.side().devices.get().glyph_width(font, glyph)
    }

    /// `Font_DrawScaleChar`: puts a glyph at a place; gives where the next one goes.
    fn put_glyph(&mut self, layout: &mut Layout, glyph: Drawn, [x, y]: [f32; 2]) -> f32 {
        let [scale, _] = layout.scale;
        layout.put(glyph, [x, y]);
        let font = Rc::clone(&layout.font);
        x + int_to_float(self.glyph_width(&font, glyph)) * scale
    }

    fn draw_glyphs(
        &mut self,
        (place, size): (Vec3, Vec3),
        glyphs: impl IntoIterator<Item = Drawn>,
        paint: &Paint,
    ) {
        let mut layout = self.begin_text(place, size);
        let [mut x, y] = layout.place;
        for glyph in glyphs {
            x = self.put_glyph(&mut layout, glyph, [x, y]);
        }
        self.show_text(layout, paint);
    }

    pub(super) fn show_text(&mut self, layout: Layout, paint: &Paint) {
        self.end_polygons();
        if !layout.glyphs.is_empty() {
            let drawings = &mut self.side().asked.drawings;
            drawings.push(Drawing::Text(layout.text(paint)));
        }
    }

    /// `Font_CharEndCoord`: where the glyph after `glyph` is on a line, when that is at `x`.
    pub(super) fn end_of(&mut self, font: &Font, x: i32, glyph: Drawn) -> i32 {
        const TAB: i32 = 8;
        if glyph.is_hidden() {
            return x;
        }
        if glyph.code != u32::from(b'\t') {
            return x.saturating_add(self.glyph_width(font, glyph));
        }
        let space = self.glyph_width(font, Drawn::plain(u32::from(b' ')));
        let space = if space == 0 { font.height } else { space };
        let stop = space.saturating_mul(TAB);
        let past = x.saturating_add(1);
        past.checked_rem_euclid(stop)
            .filter(|over| *over != 0)
            .map_or(past, |over| past.saturating_add(stop.saturating_sub(over)))
    }

    /// `Font_LineDraw`: a row of glyphs from the pixel `first` on.
    pub(super) fn put_row(&mut self, layout: &mut Layout, row: &[Drawn], [first, y]: [i32; 2]) {
        let font = Rc::clone(&layout.font);
        let mut x = 0;
        for glyph in row {
            if !glyph.is_hidden() && glyph.code != u32::from(b'\t') {
                layout.put(*glyph, [first.saturating_add(x), y].map(int_to_float));
            }
            x = self.end_of(&font, x, *glyph);
        }
    }

    /// `Font_LineWidth`.
    pub(super) fn width_of(&mut self, font: &Font, line: &[Drawn]) -> i32 {
        line.iter().fold(0, |x, glyph| self.end_of(font, x, *glyph))
    }

    /// `Font_LineBreaks`: `text` as lines of no more than `width` pixels, each as where it starts
    /// and ends.
    pub(super) fn lines_of(
        &mut self,
        font: &Font,
        text: &[Drawn],
        width: i32,
    ) -> Vec<(usize, usize)> {
        /// `MAX_CPRINT_LINES`.
        const MOST: usize = 512;
        const ENDS: [u32; 2] = [0x0a, 0x0b];
        let is_end = |glyph: &Drawn| !glyph.is_hidden() && ENDS.contains(&glyph.code);
        let mut lines = Vec::new();
        let mut start = 0;
        while start < text.len() && lines.len() < MOST {
            let mut end = start;
            let mut x = 0;
            while let Some(glyph) = text.get(end).filter(|glyph| x <= width && !is_end(glyph)) {
                x = self.end_of(font, x, *glyph);
                end = end.saturating_add(1);
            }
            if x > width {
                let line = text.get(start..end).unwrap_or_default();
                // The line ends before its last word, or before its last glyph when it is one word.
                let space = line.iter().rposition(|glyph| glyph.code <= u32::from(b' '));
                end = match space.filter(|space| *space > 0) {
                    Some(space) => start.saturating_add(space),
                    None => end.saturating_sub(1),
                };
            }
            lines.push((start, end));
            let rest = text.get(end..).unwrap_or_default();
            let is_passed = |glyph: &&Drawn| glyph.is_hidden() || glyph.code == u32::from(b' ');
            let passed = rest.iter().take_while(is_passed).count();
            let mut next = end.saturating_add(passed);
            if text.get(next).is_some_and(is_end) {
                next = next.saturating_add(1);
            }
            // A glyph that is wider than the field has a line of its own.
            start = next.max(start.saturating_add(1));
        }
        lines
    }

    /// `SCR_DrawCenterString`: draws `text` in a field, and gives how many lines it has.
    fn text_field(
        &mut self,
        (corner, size): (Vec3, Vec3),
        flags: &FieldFlags,
        text: &[Drawn],
    ) -> usize {
        /// The widest plaque, the least width it has, and the room around its text.
        const PLAQUE: f32 = 320.0;
        const LEAST_PLAQUE: f32 = 32.0;
        const EDGE: f32 = 16.0;
        const CURSOR: u32 = 0xe00b;
        let (mut left, mut width) = (corner.x(), size.x());
        let (top, bottom) = (corner.y(), corner.y() + size.y());
        if flags.asks(FieldFlags::PLAQUE) {
            if width > PLAQUE {
                left = whole(left + whole(width * HALF)) - PLAQUE * HALF;
                width = PLAQUE;
            }
            if width < LEAST_PLAQUE {
                return 0;
            }
            left += EDGE;
            width -= 2.0 * EDGE;
        }
        let scale = self.font_scale().map_or(1.0, |scale| scale.y());
        let font = Rc::new(self.chosen_font(PLAIN_SIZE * scale));
        let screen = self.side().frame.screen;
        let [from_x, from_y] = screen.to_pixels([left, top]);
        let [to_x, to_y] = screen.to_pixels([left + width, bottom]);
        let room = to_x.saturating_sub(from_x);
        let wrapped = if flags.asks(FieldFlags::NO_WRAP) {
            i32::MAX
        } else {
            room
        };
        let lines = self.lines_of(&font, text, wrapped);
        let count = i32::try_from(lines.len()).unwrap_or(i32::MAX);
        let line_height = font.height;
        let mut y = flags.first_line((from_y, to_y), (count, line_height));
        let mut layout = Layout::unscaled(Rc::clone(&font), screen);
        if flags.asks(FieldFlags::PLAQUE) {
            let high = int_to_float(count.saturating_mul(line_height));
            let [_, high] = layout.unit([0.0, high]);
            let [_, above] = layout.unit([0.0, int_to_float(y)]);
            self.text_box((left, above), (width, high));
        }
        let cursor = screen.to_pixels(self.side().frame.mouse.place);
        let is_typed = flags.asks(FieldFlags::TYPED);
        for (start, end) in &lines {
            if y >= to_y {
                break;
            }
            let line = text.get(*start..*end).unwrap_or_default();
            let left_over = room.saturating_sub(self.width_of(&font, line));
            let first = if flags.asks(FieldFlags::RIGHT) {
                from_x.saturating_add(left_over)
            } else if flags.asks(FieldFlags::LEFT) {
                from_x
            } else {
                from_x.saturating_add(left_over.checked_div(2).unwrap_or(0))
            };
            if is_typed {
                // The time since a field was first drawn is always 0, so none of it is typed yet.
                let now = self.side().frame.now;
                if !flags.asks(FieldFlags::STAYS) && is_shown(now) {
                    let place = [first, y].map(int_to_float);
                    layout.put(Drawn::plain(CURSOR), place);
                }
                break;
            }
            self.underline(&layout, line, ([first, y], cursor));
            self.put_row(&mut layout, line, [first, y]);
            y = y.saturating_add(line_height);
        }
        self.show_text(layout, &WHITE);
        lines.len()
    }

    /// Draws a line under the link that the mouse is over.
    fn underline(
        &mut self,
        layout: &Layout,
        line: &[Drawn],
        ([first, y], [mouse_x, mouse_y]): ([i32; 2], [i32; 2]),
    ) {
        const THICK: i32 = 2;
        const SHADE: f32 = 0.3;
        let font = Rc::clone(&layout.font);
        let below = y.saturating_add(font.height);
        if !(y..below).contains(&mouse_y) {
            return;
        }
        let mut ends = Vec::with_capacity(line.len().saturating_add(1));
        ends.push(first);
        let mut x = 0;
        for glyph in line {
            x = self.end_of(&font, x, *glyph);
            ends.push(first.saturating_add(x));
        }
        let mut spans = ends.iter().zip(ends.iter().skip(1));
        let Some(over) = spans.position(|(from, to)| (*from..*to).contains(&mouse_x)) else {
            return;
        };
        let is_mark = |glyph: &Drawn, bracket: u8| {
            glyph.is_link_mark() && glyph.is_hidden() && glyph.code == u32::from(bracket)
        };
        let before = line.get(..over).unwrap_or_default();
        let mark = before
            .iter()
            .rposition(|glyph| is_mark(glyph, b'[') || is_mark(glyph, b']'));
        let Some(start) =
            mark.filter(|mark| line.get(*mark).is_some_and(|glyph| is_mark(glyph, b'[')))
        else {
            return;
        };
        let after = line.get(start..).unwrap_or_default();
        let length = after.iter().position(|glyph| is_mark(glyph, b']'));
        let end = length.map_or(line.len(), |length| start.saturating_add(length));
        let place_of = |number: usize| ends.get(number).copied().unwrap_or(first);
        let (from, to) = (place_of(start), place_of(end));
        let corner = [from, below.saturating_sub(THICK)].map(int_to_float);
        let size = [to.saturating_sub(from), THICK].map(int_to_float);
        let [corner, size] = [corner, size].map(|pair| {
            let [x, y] = layout.unit(pair);
            Vec3::new(x, y, 0.0)
        });
        let paint = Paint {
            color: Vec3::splat(SHADE),
            ..WHITE
        };
        self.fill((corner, size), &paint);
    }

    /// `Draw_ApproxTextBox`: the plaque behind a text.
    fn text_box(&mut self, (left, top): (f32, f32), (width, height): (f32, f32)) {
        const TILE: f32 = 8.0;
        const WIDE: f32 = 16.0;
        const SHADE: f32 = 0.1;
        const SOLID: f32 = 0.9;
        let (left, top) = (left - TILE, top - TILE);
        if self.picture_size(b"gfx/box_tl.lmp").is_none() {
            let paint = Paint {
                color: Vec3::splat(SHADE),
                alpha: SOLID,
                ..WHITE
            };
            let size = Vec3::new(width + WIDE, height + WIDE, 0.0);
            self.fill((Vec3::new(left, top, 0.0), size), &paint);
            return;
        }
        let rows = (height / TILE).ceil();
        let columns = (width / WIDE).ceil();
        let top = top - (rows * TILE - height) / 2.0;
        let left = left - (columns * WIDE - width) / 2.0;
        let (rows, columns) = (float_to_int(rows), float_to_int(columns));
        let right = left + TILE + int_to_float(columns) * WIDE;
        let middles = (0..columns).map(|column| {
            let x = left + TILE + int_to_float(column) * WIDE;
            (x, WIDE, ["tm", "mm", "mm2", "bm"])
        });
        let sides = core::iter::once((left, TILE, ["tl", "ml", "ml", "bl"]))
            .chain(middles)
            .chain([(right, TILE, ["tr", "mr", "mr", "br"])]);
        for (x, wide, [first, row, later, last]) in sides {
            let part = |number: i32| match number {
                0 => first,
                1 => row,
                number if number <= rows => later,
                _ => last,
            };
            for number in 0..=rows.saturating_add(1) {
                let place = Vec3::new(x, top + int_to_float(number) * TILE, 0.0);
                let name = format!("gfx/box_{}.lmp", part(number)).into_bytes();
                let size = Vec3::new(wide, TILE, 0.0);
                self.picture((place, size), (name, WHOLE), &WHITE);
            }
        }
    }
}
