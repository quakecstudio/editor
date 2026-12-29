// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/gl_screen.c, SCR_RSShot_f, MipColor, SCR_DrawCharToSnap, SCR_DrawStringToSnap, WritePCXfile

//! GLQuakeWorld's remote screenshot (`docs/spec/quakeworld.md`, QW-18.4 and QW-18.5): the
//! frame read back, shrunk to 320 by 200, matched to the palette, stamped with the time, the
//! server and the player's name, and written as a PCX file for the client to upload.

use qs_wad::Conchars;

use super::Play;

/// `RSSHOT_WIDTH` and `RSSHOT_HEIGHT`, the most the screenshot keeps of each side.
const RSSHOT_SIZE: [i32; 2] = [320, 200];
/// The bytes of a pixel `glReadPixels` reads, `GL_RGB`.
const RGB: usize = 3;
/// The bytes of a pixel of the frame given, RGBA.
const RGBA: usize = 4;
/// `bestdist = 256*256*3;`.
const FARTHEST: i32 = 256 * 256 * 3;
/// A character's side, in pixels.
const CHAR_SIDE: isize = 8;
/// [`CHAR_SIDE`] as the bytes of one row of a character's glyph.
const GLYPH_ROW: usize = 8;
/// "`dest -= width`" below the top row each stamp is drawn from: the date's, the server's and
/// the name's rows, `h - 1`, `h - 11` and `h - 21`.
const STAMP_ROWS: [i32; 3] = [1, 11, 21];
/// `char st[80]` after "`st[sizeof(st) - 1] = 0;`": the most of a stamp drawn.
const STAMP_LIMIT: usize = 79;
/// `draw_chars[i] == 0` becomes "`255; // proper transparent color`" in `Draw_Init`.
const CHAR_TRANSPARENT: u8 = 255;
/// `unsigned char palette[48]` of `pcx_t`.
const PCX_HEADER_PALETTE: usize = 48;
/// `char filler[58]` of `pcx_t`.
const PCX_FILLER: usize = 58;
/// "`pcx->manufacturer = 0x0a; // PCX id`".
const PCX_MANUFACTURER: u8 = 0x0a;
/// "`pcx->version = 5; // 256 color`".
const PCX_VERSION: u8 = 5;
/// "`pcx->encoding = 1; // uncompressed`".
const PCX_ENCODING: u8 = 1;
/// "`pcx->bits_per_pixel = 8; // 256 color`".
const PCX_BITS: u8 = 8;
/// "`pcx->color_planes = 1; // chunky image`".
const PCX_PLANES: u8 = 1;
/// "`pcx->palette_type = LittleShort(2); // not a grey scale`".
const PCX_PALETTE_TYPE: u16 = 2;
/// "`if ( (*data & 0xc0) != 0xc0)`": a byte written as itself; else after a run of one.
const PCX_RUN_BITS: u8 = 0xc0;
/// "`*pack++ = 0xc1;`".
const PCX_RUN_OF_ONE: u8 = 0xc1;
/// "`*pack++ = 0x0c; // palette ID byte`".
const PCX_PALETTE_ID: u8 = 0x0c;

/// The pixels `glReadPixels` reads of the frame: `width` by `height`, RGBA, row by row from
/// the top.
#[derive(Clone, Copy, Debug)]
pub struct ReadPixels<'a> {
    /// `glwidth`.
    pub width: u32,
    /// `glheight`.
    pub height: u32,
    /// The pixels.
    pub rgba: &'a [u8],
}

/// The text `SCR_RSShot_f` writes into the screenshot's top right, each line below the last:
/// `ctime`'s date, `cls.servername` and the `name` setting.
#[derive(Clone, Copy, Debug)]
pub struct Stamps<'a> {
    /// "`strcpy(st, ctime(&now)); st[strlen(st) - 1] = 0;`": the date with no line feed.
    pub date: &'a [u8],
    /// `cls.servername`.
    pub server: &'a [u8],
    /// `name.string`.
    pub name: &'a [u8],
}

/// One 8-bit image `w` wide in a buffer `glReadPixels` filled, rows from the bottom, as
/// `SCR_RSShot_f` works on it in place.
struct Snap {
    buf: Vec<u8>,
    w: usize,
}

impl Snap {
    /// `SCR_DrawCharToSnap (num, dest, width)`: the 8 by 8 character `num` of `draw_chars`
    /// from `dest` down, each row `width` before the last; `Draw_Init`'s 255 for a 0 is never
    /// 0, so "`if (source[x])`" always copies it.
    fn draw_char(&mut self, chars: &Conchars<'_>, num: u8, dest: isize) {
        let glyph = chars.glyph(num);
        let width = isize::try_from(self.w).unwrap_or(0);
        let mut line = dest;
        for row in glyph.as_chunks::<GLYPH_ROW>().0 {
            for (x, &source) in (0..).zip(row) {
                let at = usize::try_from(line.saturating_add(x)).ok();
                if let Some(dest) = at.and_then(|at| self.buf.get_mut(at)) {
                    *dest = if source == 0 {
                        CHAR_TRANSPARENT
                    } else {
                        source
                    };
                }
            }
            line = line.saturating_sub(width);
        }
    }

    /// `SCR_DrawStringToSnap (s, buf, x, y, width)`: each character 8 right of the last from
    /// "`dest = buf + ((y * width) + x);`". A place before the buffer or past it is not
    /// written: id's writes there, outside its allocation.
    fn draw_string(&mut self, chars: &Conchars<'_>, text: &[u8], [x, y]: [isize; 2]) {
        let width = isize::try_from(self.w).unwrap_or(0);
        let mut dest = y.saturating_mul(width).saturating_add(x);
        for &num in text {
            self.draw_char(chars, num, dest);
            dest = dest.saturating_add(CHAR_SIDE);
        }
    }
}

/// `MipColor (r, g, b)`: the first of the palette's 256 colours nearest by the sum of the
/// squares of the differences.
fn mip_color(palette: &[[u8; 3]; 256], [r, g, b]: [i32; 3]) -> u8 {
    let mut best = 0;
    let mut bestdist = FARTHEST;
    for (i, colour) in (0..=u8::MAX).zip(palette) {
        let [r1, g1, b1] = [(colour[0], r), (colour[1], g), (colour[2], b)]
            .map(|(c, v)| i32::from(c).saturating_sub(v));
        let dist = r1
            .saturating_mul(r1)
            .saturating_add(g1.saturating_mul(g1))
            .saturating_add(b1.saturating_mul(b1));
        if dist < bestdist {
            bestdist = dist;
            best = i;
        }
    }
    best
}

/// `WritePCXfile (filename, data, width, height, rowbytes, palette, true)` for an image
/// `width` wide whose rows run from the bottom: the header, each row from the top with a byte
/// whose two high bits are set after a run of one, then `0x0c` and the palette.
fn write_pcx(data: &[u8], [width, height]: [usize; 2], palette: &[[u8; 3]; 256]) -> Vec<u8> {
    let short = |n: usize| u16::try_from(n).unwrap_or(u16::MAX).to_le_bytes();
    let mut pcx = vec![PCX_MANUFACTURER, PCX_VERSION, PCX_ENCODING, PCX_BITS];
    pcx.extend([0, 0, 0, 0]);
    pcx.extend(short(width.saturating_sub(1)));
    pcx.extend(short(height.saturating_sub(1)));
    pcx.extend(short(width));
    pcx.extend(short(height));
    pcx.extend([0; PCX_HEADER_PALETTE]);
    // `reserved`, left as `Hunk_TempAlloc` clears it.
    pcx.push(0);
    pcx.push(PCX_PLANES);
    pcx.extend(short(width));
    pcx.extend(PCX_PALETTE_TYPE.to_le_bytes());
    pcx.extend([0; PCX_FILLER]);
    for row in (0..height).rev() {
        let start = row.saturating_mul(width);
        for &byte in data
            .get(start..start.saturating_add(width))
            .unwrap_or_default()
        {
            if byte & PCX_RUN_BITS == PCX_RUN_BITS {
                pcx.push(PCX_RUN_OF_ONE);
            }
            pcx.push(byte);
        }
    }
    pcx.push(PCX_PALETTE_ID);
    pcx.extend(palette.iter().flatten());
    pcx
}

impl Play {
    /// `SCR_RSShot_f`'s file (QW-18.4, QW-18.5) of the frame `frame` read back: `w` by `h`,
    /// 320 by 200 or the frame's own side where the 2D layer is narrower or shorter; each
    /// pixel the average of the frame's under it, stored red, blue, green, "`*dest++ = r;
    /// *dest++ = b; *dest++ = g;`", and matched to the palette by `MipColor` in that order;
    /// the stamps right-aligned at the top; written as `WritePCXfile`'s PCX. Each step works in
    /// place in the one buffer as id's does.
    #[must_use]
    pub fn remote_screenshot(&self, frame: ReadPixels<'_>, stamps: Stamps<'_>) -> Vec<u8> {
        let palette: [[u8; 3]; 256] = core::array::from_fn(|i| {
            let [r, g, b, _] = self.palette.rgba(u8::try_from(i).unwrap_or(u8::MAX));
            [r, g, b]
        });
        let glwidth = usize::try_from(frame.width).unwrap_or(0);
        let glheight = usize::try_from(frame.height).unwrap_or(0);
        // `glReadPixels (glx, gly, glwidth, glheight, GL_RGB, ...)`: rows from the bottom.
        let mut newbuf = vec![0_u8; glwidth.saturating_mul(glheight).saturating_mul(RGB)];
        for (row, out) in newbuf
            .chunks_exact_mut(glwidth.saturating_mul(RGB).max(1))
            .enumerate()
        {
            let from = glheight.saturating_sub(1).saturating_sub(row);
            let start = from.saturating_mul(glwidth).saturating_mul(RGBA);
            let line = frame
                .rgba
                .get(start..start.saturating_add(glwidth.saturating_mul(RGBA)))
                .unwrap_or_default();
            let (pixels, _) = out.as_chunks_mut::<RGB>();
            let (texels, _) = line.as_chunks::<RGBA>();
            for (pixel, &[r, g, b, _]) in pixels.iter_mut().zip(texels) {
                *pixel = [r, g, b];
            }
        }
        let [vid_width, vid_height] = self.screen;
        let side = |vid: i32, gl: usize, most: i32| {
            if vid < most {
                gl
            } else {
                usize::try_from(most).unwrap_or(0)
            }
        };
        let w = side(vid_width, glwidth, RSSHOT_SIZE[0]);
        let h = side(vid_height, glheight, RSSHOT_SIZE[1]);
        shrink(&mut newbuf, [glwidth, glheight], [w, h]);
        // "convert to eight bit": `dest = newbuf + (w * y)` from `src = newbuf + (w * 3 * y)`.
        for i in 0..w.saturating_mul(h) {
            let src = i.saturating_mul(RGB);
            let colour = [0, 1, 2]
                .map(|c| i32::from(newbuf.get(src.saturating_add(c)).copied().unwrap_or(0)));
            if let Some(dest) = newbuf.get_mut(i) {
                *dest = mip_color(&palette, colour);
            }
        }
        let mut snap = Snap { buf: newbuf, w };
        if let Ok(chars) = Conchars::parse(self.pics.draw_chars()) {
            let height = isize::try_from(h).unwrap_or(0);
            let width = isize::try_from(w).unwrap_or(0);
            for (text, below) in [stamps.date, stamps.server, stamps.name]
                .into_iter()
                .zip(STAMP_ROWS)
            {
                let text = text.get(..STAMP_LIMIT).unwrap_or(text);
                let text = text
                    .iter()
                    .position(|&c| c == 0)
                    .and_then(|end| text.get(..end))
                    .unwrap_or(text);
                let length = isize::try_from(text.len()).unwrap_or(0);
                let x = width.saturating_sub(length.saturating_mul(CHAR_SIDE));
                let y = height.saturating_sub(isize::try_from(below).unwrap_or(0));
                snap.draw_string(&chars, text, [x, y]);
            }
        }
        write_pcx(&snap.buf, [w, h], &palette)
    }
}

/// `SCR_RSShot_f`'s average of the `glwidth` by `glheight` frame in `buf` into `w` by `h`, in
/// place: "`fracw = (float)glwidth / (float)w;`", each pixel the integer average of the frame's
/// pixels from "`dx = x * fracw;`" to "`dex = (x + 1) * fracw;`", at least one, and so down,
/// written "`*dest++ = r; *dest++ = b; *dest++ = g;`". A pixel past the buffer is read as 0 and
/// not written: id's reads and writes there, outside its allocation.
fn shrink(buf: &mut [u8], [glwidth, glheight]: [usize; 2], [w, h]: [usize; 2]) {
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec QW-18.4: `(float)glwidth / (float)w`, ints made floats"
    )]
    let frac = |gl: usize, n: usize| gl as f32 / n as f32;
    let fracw = frac(glwidth, w);
    let frach = frac(glheight, h);
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "spec QW-18.4: `dx = x * fracw;`, an int times a float stored in an int"
    )]
    let at = |n: usize, f: f32| (n as f32 * f) as usize;
    let read = |buf: &[u8], i: usize| u32::from(buf.get(i).copied().unwrap_or(0));
    for y in 0..h {
        for x in 0..w {
            let dx = at(x, fracw);
            let mut dex = at(x.saturating_add(1), fracw);
            if dex == dx {
                dex = dex.saturating_add(1);
            }
            let mut dy = at(y, frach);
            let mut dey = at(y.saturating_add(1), frach);
            if dey == dy {
                dey = dey.saturating_add(1);
            }
            let (mut r, mut g, mut b, mut count) = (0_u32, 0_u32, 0_u32, 0_u32);
            while dy < dey {
                let mut src = glwidth
                    .saturating_mul(RGB)
                    .saturating_mul(dy)
                    .saturating_add(dx.saturating_mul(RGB));
                for _ in dx..dex {
                    r = r.saturating_add(read(buf, src));
                    g = g.saturating_add(read(buf, src.saturating_add(1)));
                    b = b.saturating_add(read(buf, src.saturating_add(2)));
                    src = src.saturating_add(RGB);
                    count = count.saturating_add(1);
                }
                dy = dy.saturating_add(1);
            }
            let dest = w
                .saturating_mul(RGB)
                .saturating_mul(y)
                .saturating_add(x.saturating_mul(RGB));
            for (offset, sum) in [r, b, g].into_iter().enumerate() {
                let value = sum.checked_div(count).unwrap_or(0);
                if let Some(slot) = buf.get_mut(dest.saturating_add(offset)) {
                    *slot = u8::try_from(value).unwrap_or(u8::MAX);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
