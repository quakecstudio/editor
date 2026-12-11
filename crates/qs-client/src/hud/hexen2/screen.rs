// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_screen.c, FindTextBreaks, SCR_DrawCenterString, UpdateInfoMessage, Plaque_Draw, Info_Plaque_Draw, Bottom_Plaque_Draw, I_Print, SB_IntermissionOverlay
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_string.c, CL_LoadInfoStrings, CL_GetInfoString
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/menu.c, M_Print

//! Hexen II's text on the screen (H2-24): the centre print, the plaque, the mission pack's
//! objectives and the intermission's story, each broken into lines by `FindTextBreaks`.

use qc_vm::convert::float_to_int;

use crate::hud::{Anchor, HudItem, Placed};
use crate::menu::text_box;

/// "`#define MAXLINES 27`": the most lines `FindTextBreaks` breaks a message into.
const MAX_LINES: usize = 27;
/// `FindTextBreaks`' width for the centre print and the intermission.
const CENTER_WIDTH: usize = 38;
/// "`#define PLAQUE_WIDTH 26`".
const PLAQUE_WIDTH: usize = 26;
/// The info plaque's width, "`PLAQUE_WIDTH+4`", and its box's, "`PLAQUE_WIDTH + 4 + 4`".
const INFO_WIDTH: usize = PLAQUE_WIDTH + 4;
/// The screen's text grid: 40 columns and 25 rows of 8 pixels on 320 by 200.
const COLUMNS: i32 = 40;
const ROWS: i32 = 25;
const CHAR: i32 = 8;
/// The 320 by 200 screen the text is laid out on, centred on a larger one.
const VIRTUAL: [i32; 2] = [320, 200];
/// The plaques' boxes: the plaque's left edge, the info plaque's, and the box's rise above
/// the first line.
const PLAQUE_BOX_X: i32 = 32;
const INFO_BOX_X: i32 = 15;
const BOX_RISE: i32 = 16;
/// A box's width past its text's, "`PLAQUE_WIDTH + 4`".
const BOX_MARGIN: usize = 4;
/// "`by = 16`" for `INTERMISSION_PRINT_TOPMOST`.
const TOPMOST_Y: i32 = 16;
/// "`elapsed = (cl.time - cl.completed_time) * 20`": characters a second, and the delay
/// "`elapsed -= 50; /* delay about 2.5 seconds */`".
const CHARS_PER_SECOND: f32 = 20.0;
const PRINT_DELAY_CHARS: i32 = 50;
/// `INTERMISSION_PRINT_TOP`, `INTERMISSION_PRINT_TOPMOST`, `INTERMISSION_PRINT_WHITE` and
/// `INTERMISSION_PRINT_DELAY`, `engine/hexen2/client.h`.
const PRINT_TOP: i32 = 1 << 3;
const PRINT_TOPMOST: i32 = 1 << 4;
const PRINT_WHITE: i32 = 1 << 5;
const PRINT_DELAY: i32 = 1 << 6;
/// `UpdateInfoMessage`'s start, its separator, the bits of each mask and `MAX_INFO`.
const OBJECTIVES: &[u8] = b"Objectives:";
const OBJECTIVE_BREAK: &[u8] = b"@@";
const MASK_BITS: usize = 32;
const MAX_INFO: usize = 1024;

/// `FindTextBreaks`' `StartC` and `EndC`: each line's start and end in a message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextBreaks(Vec<(usize, usize)>);

impl TextBreaks {
    /// `FindTextBreaks (message, width)` (H2-24.1): a line ends at an `@`, which is not
    /// shown, or once it holds `width` characters at its last space, or where it is when it
    /// has none; at most 27 lines. `message` ends at its first NUL.
    #[must_use]
    pub fn find(message: &[u8], width: usize) -> Self {
        let at = |pos: usize| message.get(pos).copied().unwrap_or(0);
        let mut lines = Vec::new();
        let (mut pos, mut start) = (0_usize, 0_usize);
        let mut last_space: Option<usize> = None;
        loop {
            let ch = at(pos);
            if pos.saturating_sub(start) >= width || ch == b'@' || ch == 0 {
                let old_last = last_space;
                let end = match last_space {
                    Some(space) if ch != b'@' && ch != 0 => space,
                    _ => pos,
                };
                lines.push((start, end));
                if lines.len() == MAX_LINES {
                    break;
                }
                start = match (ch, old_last) {
                    (b'@', _) => pos.saturating_add(1),
                    (_, None) => end,
                    (_, Some(_)) => end.saturating_add(1),
                };
                last_space = None;
            }
            match ch {
                b' ' => last_space = Some(pos),
                0 => break,
                _ => {}
            }
            pos = pos.saturating_add(1);
        }
        Self(lines)
    }

    /// The number of lines, `lines`.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.0.len()
    }

    /// Each line of `message`, "`strncpy (temp, &message[StartC[i]], cnt)`".
    pub fn lines<'m>(&self, message: &'m [u8]) -> impl Iterator<Item = &'m [u8]> {
        self.0.iter().map(move |&(start, end)| {
            let line = message.get(start..end).unwrap_or_default();
            let nul = line.iter().position(|&b| b == 0).unwrap_or(line.len());
            line.get(..nul).unwrap_or_default()
        })
    }
}

/// `infolist.txt`, the mission pack's objectives (H2-24.4): `CL_LoadInfoStrings`' lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InfoStrings(Vec<Vec<u8>>);

impl InfoStrings {
    /// `CL_LoadInfoStrings` of the file's bytes, read to its first NUL: a line ends at each
    /// byte that is the first line end the file has, `\r` or `\n`, and the next starts after
    /// it; each other line end moves the next line's start a byte on, "`start++`", wherever
    /// it is. A line runs from its start to the next line end. `None` with no line end,
    /// "`no string lines found`".
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let line_end = |b: u8| b == b'\r' || b == b'\n';
        let newline = *text.iter().find(|&&b| line_end(b))?;
        let mut starts = Vec::new();
        let mut start = 0_usize;
        for (i, &b) in text.iter().enumerate() {
            if b == newline {
                starts.push(start);
                start = i.saturating_add(1);
            } else if line_end(b) {
                start = start.saturating_add(1);
            }
        }
        let lines = starts
            .into_iter()
            .map(|start| {
                let rest = text.get(start..).unwrap_or_default();
                let end = rest.iter().position(|&b| line_end(b)).unwrap_or(rest.len());
                rest.get(..end).unwrap_or_default().to_vec()
            })
            .collect();
        Some(Self(lines))
    }

    /// `info_string_count`.
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// `UpdateInfoMessage` (H2-24.4): "`Objectives:`", then for each bit set of `masks`,
    /// the first's from bit 0 and the second's from line 32, "`@@`" and the line; at most
    /// 1023 bytes. A line past the file's, which C reads past its index, adds nothing.
    #[must_use]
    pub fn message(&self, masks: [u32; 2]) -> Vec<u8> {
        let mut out = OBJECTIVES.to_vec();
        for (n, mask) in (0_usize..).step_by(MASK_BITS).zip(masks) {
            for bit in 0..MASK_BITS {
                let set = u32::try_from(bit)
                    .ok()
                    .and_then(|b| 1_u32.checked_shl(b))
                    .is_some_and(|b| mask & b != 0);
                if set {
                    out.extend_from_slice(OBJECTIVE_BREAK);
                    let line = n.checked_add(bit).and_then(|i| self.0.get(i));
                    out.extend_from_slice(line.map_or(&[][..], Vec::as_slice));
                }
            }
        }
        out.truncate(MAX_INFO.saturating_sub(1));
        out
    }
}

/// The intermission's story as `SB_IntermissionOverlay` prints it (H2-24.5).
#[derive(Clone, Copy, Debug)]
pub struct Story<'a> {
    /// `Host_GetString (cl.message_index)`.
    pub message: &'a [u8],
    /// `cl.intermission_flags`.
    pub flags: i32,
    /// `cl.time - cl.completed_time`.
    pub since: f32,
    /// `cl.lasting_time`.
    pub lasting_time: i32,
}

/// What a story printed: its characters, and whether its screen has lasted, so that the next
/// is set up, "`CL_SetupIntermission (cl.intermission_next)`".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printed {
    /// The characters.
    pub items: Vec<Placed>,
    /// Whether every line is out and the screen has lasted its time.
    pub lasted: Lasted,
}

/// Whether an intermission's screen has lasted its `lasting_time`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lasted {
    /// Not yet, or it has none.
    #[default]
    Showing,
    /// Its time is up: the next screen follows.
    Over,
}

/// Which plaque a box holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plaque {
    /// `Plaque_Draw`'s, broken at 26 in a box 30 wide at 32.
    Message,
    /// `Bottom_Plaque_Draw`'s, the intro's centre print: `Message`'s, at the bottom.
    Bottom,
    /// `Info_Plaque_Draw`'s, broken at 30 in a box 34 wide at 15, at most 26 lines.
    Objectives,
}

impl Plaque {
    /// The width its message is broken at.
    const fn width(self) -> usize {
        match self {
            Self::Message | Self::Bottom => PLAQUE_WIDTH,
            Self::Objectives => INFO_WIDTH,
        }
    }

    /// Its box's left edge.
    const fn box_x(self) -> i32 {
        match self {
            Self::Message | Self::Bottom => PLAQUE_BOX_X,
            Self::Objectives => INFO_BOX_X,
        }
    }
}

/// Hexen II's text on a screen of `vid.width` by `vid.height`.
#[derive(Clone, Copy, Debug)]
pub struct Hexen2Screen {
    /// `vid.width` and `vid.height`.
    pub screen: [i32; 2],
}

impl Hexen2Screen {
    /// "`(vid.height - 200)>>1`".
    fn centring_y(self) -> i32 {
        let [_, height] = self.screen;
        height.saturating_sub(VIRTUAL[1]) >> 1
    }

    /// The first row of `lines` centred on the 25 rows: "`(25-lines) * 8 / 2`".
    fn first_row(lines: usize) -> i32 {
        let lines = i32::try_from(lines).unwrap_or(i32::MAX);
        ROWS.saturating_sub(lines)
            .saturating_mul(CHAR)
            .checked_div(2)
            .unwrap_or(0)
    }

    /// The first row of `lines` ending two rows above the last whole row: "`by =
    /// (((vid.height) / 8) - lines - 2) * 8`".
    fn bottom_row(self, lines: usize) -> i32 {
        let [_, height] = self.screen;
        let lines = i32::try_from(lines).unwrap_or(i32::MAX);
        height
            .checked_div(CHAR)
            .unwrap_or(0)
            .saturating_sub(lines)
            .saturating_sub(2)
            .saturating_mul(CHAR)
    }

    /// A line's left edge centred on the 40 columns: "`(40-strlen(temp)) * 8 / 2`".
    fn line_x(line: &[u8]) -> i32 {
        let length = i32::try_from(line.len()).unwrap_or(i32::MAX);
        COLUMNS
            .saturating_sub(length)
            .saturating_mul(CHAR)
            .checked_div(2)
            .unwrap_or(0)
    }

    /// `M_Print` of each line of `message` broken at `breaks` from row `y`, centred: each
    /// byte in the font's second half, "`((unsigned char)(*str))+256`".
    fn print(message: &[u8], breaks: &TextBreaks, y: i32, out: &mut Vec<Placed>) {
        let mut y = y;
        for line in breaks.lines(message) {
            let mut x = Self::line_x(line);
            for &ch in line {
                out.push(Placed {
                    anchor: Anchor::Centered,
                    item: HudItem::HighChar { x, y, ch },
                });
                x = x.saturating_add(CHAR);
            }
            y = y.saturating_add(CHAR);
        }
    }

    /// `SCR_DrawCenterString` (H2-24.2): `message` broken at 38, its lines centred across and
    /// down the 320 by 200 screen in the middle of this one.
    #[must_use]
    pub fn center_string(self, message: &[u8]) -> Vec<Placed> {
        let breaks = TextBreaks::find(message, CENTER_WIDTH);
        let y = Self::first_row(breaks.count()).saturating_add(self.centring_y());
        let mut out = Vec::new();
        Self::print(message, &breaks, y, &mut out);
        out
    }

    /// `Plaque_Draw` (H2-24.3): nothing for an empty `message`; else broken at 26, in a box
    /// 30 wide at 32, its lines as the centre print's.
    #[must_use]
    pub fn plaque(self, message: &[u8]) -> Vec<Placed> {
        self.boxed(message, Plaque::Message)
    }

    /// `Bottom_Plaque_Draw` (H2-24.6): the intro's centre print as a plaque whose last line
    /// is two rows above the screen's last whole row.
    #[must_use]
    pub fn bottom_plaque(self, message: &[u8]) -> Vec<Placed> {
        self.boxed(message, Plaque::Bottom)
    }

    /// `Info_Plaque_Draw` (H2-24.4): nothing without objectives or for an empty `message`;
    /// else broken at 30 in a box 34 wide at 15, at most 26 lines.
    #[must_use]
    pub fn info_plaque(self, message: &[u8], infos: &InfoStrings) -> Vec<Placed> {
        if infos.count() == 0 {
            return Vec::new();
        }
        self.boxed(message, Plaque::Objectives)
    }

    /// A plaque of `message` as `plaque` boxes it: "`M_DrawTextBox (x, by - 16, width + 4,
    /// lines + 2)`", the objectives' line overflow cut to 26 lines.
    fn boxed(self, message: &[u8], plaque: Plaque) -> Vec<Placed> {
        if message.first().is_none_or(|&b| b == 0) {
            return Vec::new();
        }
        let width = plaque.width();
        let mut breaks = TextBreaks::find(message, width);
        if plaque == Plaque::Objectives && breaks.count() == MAX_LINES {
            // "`Con_DPrintf("%s: line overflow error\n", ...); lines = MAXLINES-1;`"
            breaks.0.truncate(MAX_LINES.saturating_sub(1));
        }
        let y = match plaque {
            Plaque::Message | Plaque::Objectives => {
                Self::first_row(breaks.count()).saturating_add(self.centring_y())
            }
            Plaque::Bottom => self.bottom_row(breaks.count()),
        };
        let mut out = Vec::new();
        let box_width = i32::try_from(width.saturating_add(BOX_MARGIN)).unwrap_or(i32::MAX);
        let lines = i32::try_from(breaks.count().saturating_add(2)).unwrap_or(i32::MAX);
        text_box(
            &mut out,
            plaque.box_x(),
            y.saturating_sub(BOX_RISE),
            box_width,
            lines,
        );
        Self::print(message, &breaks, y, &mut out);
        out
    }

    /// `SB_IntermissionOverlay`'s story (H2-24.5): `elapsed`, 20 characters a second since
    /// the level was completed, less 50 with `INTERMISSION_PRINT_DELAY`, are printed line by
    /// line of the message broken at 38, from row 16 with `INTERMISSION_PRINT_TOPMOST`, else
    /// centred on the 25 rows; each line centred across, down the 200 rows in the middle
    /// unless printed at the top; `I_Print`'s characters in the font's second half unless
    /// `INTERMISSION_PRINT_WHITE`. With every line out and `lasting_time` set, the screen has
    /// lasted once the characters left reach 20 times it.
    #[must_use]
    pub fn story(self, story: Story<'_>) -> Printed {
        let mut elapsed = float_to_int(story.since * CHARS_PER_SECOND);
        if story.flags & PRINT_DELAY != 0 {
            elapsed = elapsed.saturating_sub(PRINT_DELAY_CHARS).max(0);
        }
        let breaks = TextBreaks::find(story.message, CENTER_WIDTH);
        let mut y = if story.flags & PRINT_TOPMOST != 0 {
            TOPMOST_Y
        } else {
            Self::first_row(breaks.count())
        };
        let drop = if story.flags & (PRINT_TOP | PRINT_TOPMOST) == 0 {
            self.centring_y()
        } else {
            0
        };
        let mut out = Vec::new();
        let mut printed = 0_usize;
        for line in breaks.lines(story.message) {
            let size = i32::try_from(line.len()).unwrap_or(i32::MAX).min(elapsed);
            let shown = line
                .get(..usize::try_from(size).unwrap_or(0))
                .unwrap_or_default();
            let mut x = Self::line_x(shown);
            for &ch in shown {
                let item = if story.flags & PRINT_WHITE == 0 {
                    HudItem::HighChar {
                        x,
                        y: y.saturating_add(drop),
                        ch,
                    }
                } else {
                    HudItem::Char {
                        x,
                        y: y.saturating_add(drop),
                        ch,
                    }
                };
                out.push(Placed {
                    anchor: Anchor::Centered,
                    item,
                });
                x = x.saturating_add(CHAR);
            }
            elapsed = elapsed.saturating_sub(size);
            if elapsed <= 0 {
                break;
            }
            printed = printed.saturating_add(1);
            y = y.saturating_add(CHAR);
        }
        let lasted = printed == breaks.count()
            && story.lasting_time != 0
            && elapsed
                >= story
                    .lasting_time
                    .saturating_mul(float_to_int(CHARS_PER_SECOND));
        Printed {
            items: out,
            lasted: if lasted {
                Lasted::Over
            } else {
                Lasted::Showing
            },
        }
    }
}

#[cfg(test)]
mod tests;
