// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/sbar.c, Sbar_DrawPic, Sbar_DrawSubPic, Sbar_DrawTransPic, Sbar_DrawCharacter, Sbar_DrawString, Sbar_DrawNum, Sbar_SortFrags, Sbar_SortTeams, Sbar_ColorForMap, Sbar_SoloScoreboard, Sbar_DrawInventory, Sbar_DrawFrags, Sbar_DrawFace, Sbar_DrawNormal, Sbar_Draw, Sbar_TeamOverlay, Sbar_DeathmatchOverlay, Sbar_MiniDeathmatchOverlay, Sbar_IntermissionOverlay, Sbar_FinaleOverlay

//! QuakeWorld's status bar, scoreboards and overlays (QW-16): `QW/client/sbar.c`, drawn in
//! the 2D layer's own coordinates from its left edge, with the heads-up layout of `cl_sbar 0`,
//! the ping, loss and time columns, the team scores and the small scoreboard beside the bar.
//!
//! Implements QW-16.

use qc_vm::convert::{double_to_int, float_to_int, int_to_float};

use super::{
    Anchor, CHAR_SIZE, Flash, HUD_FLASH_FRAMES, HUD_LOW_AMMO, HUD_LOW_ARMOR, HUD_LOW_HEALTH,
    HUD_NUM_WIDTH, HUD_SBAR_HEIGHT, HUD_WEAPONS, HudItem, LmpX, NumberColor, Placed,
};
use qs_sim::protocol::quakeworld::STAT_ITEMS;

use crate::client::{PlayerNum, Role, Scores, stat};

const IT_SHOTGUN: i32 = 1;
const IT_SHELLS: i32 = 256;
const IT_NAILS: i32 = 512;
const IT_ROCKETS: i32 = 1024;
const IT_CELLS: i32 = 2048;
const IT_ARMOR1: i32 = 8192;
const IT_ARMOR2: i32 = 16384;
const IT_ARMOR3: i32 = 32768;
const IT_INVISIBILITY: i32 = 524_288;
const IT_INVULNERABILITY: i32 = 1_048_576;
const IT_QUAD: i32 = 4_194_304;

/// The view size below which the bar is solid whatever `cl_sbar` says (QW-16.1).
const FULL_VIEWSIZE: f32 = 100.0;
/// The widths of the 2D layer from which the frag list moves beside the bar, and the teams
/// are listed too (QW-16.5, QW-16.9).
const WIDE: i32 = 512;
const WIDER: i32 = 640;
/// The bar's width.
const BAR_WIDTH: i32 = 320;
/// The height above which a heads-up bar draws the shotgun too (QW-16.3).
const TALL: i32 = 200;
/// `Sbar_DrawCharacter`'s nudge right (QW-16.2).
const BAR_CHAR_NUDGE: i32 = 4;
/// The digits `Sbar_DrawNum` draws.
const NUMBER_DIGITS: usize = 3;
/// The armour shown while invulnerable.
const INVULNERABLE_ARMOR: i32 = 666;
/// Where `Sbar_DrawNormal` draws the armour, the face, the health, the ammo's picture and the
/// ammo.
const ARMOR_X: i32 = 24;
const FACE_X: i32 = 112;
const HEALTH_X: i32 = 136;
const AMMO_PIC_X: i32 = 224;
const AMMO_X: i32 = 248;
/// The inventory's top and its icons' row.
const INVENTORY_Y: i32 = -24;
const INVENTORY_ICONS_Y: i32 = -16;
/// The weapons: their spacing and flash, ten frames a second cycling every five.
const WEAPONS: i32 = 7;
const WEAPON_SPACING: i32 = 24;
const FLASH_RATE: f32 = 10.0;
const FLASH_CYCLE: i32 = 5;
/// The heads-up weapons: their picture's part, 24 by 16, and their column's bottom,
/// "`-68-(7-i)*16`".
const HEADSUP_WEAPON_SIZE: [i32; 2] = [24, 16];
const HEADSUP_WEAPONS_Y: i32 = -68;
/// The ammo counts: four kinds, six columns apart on the bar.
const AMMO_KINDS: i32 = 4;
const AMMO_COLUMNS: i32 = 6;
/// The heads-up ammo: the part of `ibar` each count is drawn on, "`3+(i*48), 0, 42, 11`", and
/// the counts' first column from the edge.
const HEADSUP_AMMO_LEFT: i32 = 3;
const HEADSUP_AMMO_STEP: i32 = 48;
const HEADSUP_AMMO_SIZE: [i32; 2] = [42, 11];
const HEADSUP_AMMO_TEXT: i32 = 39;
/// The small yellow digits are characters 18 to 27.
const SMALL_DIGITS: u8 = 18;
/// The items' first bit, where they are drawn and their spacing.
const ITEM_FIRST_BIT: u32 = 17;
const ITEMS: [&str; 6] = [
    "sb_key1",
    "sb_key2",
    "sb_invis",
    "sb_invuln",
    "sb_suit",
    "sb_quad",
];
const ITEMS_X: i32 = 192;
const ITEM_SPACING: i32 = 16;
/// The sigils' first bit, their count and where they are drawn.
const SIGIL_FIRST_BIT: u32 = 28;
const SIGILS: u32 = 4;
const SIGILS_X: i32 = BAR_WIDTH - 32;
/// `Sbar_DrawFrags`: the first block's column and how far above the bar it is, the blocks
/// shown, each four columns wide, a block's offset and size.
const FRAGS_COLUMN: i32 = 23;
const FRAGS_ABOVE: i32 = 23;
const FRAG_BLOCKS: usize = 4;
const FRAG_BLOCK_COLUMNS: i32 = 4;
const FRAG_BLOCK_X: i32 = 10;
const FRAG_BLOCK_WIDTH: i32 = 28;
const FRAG_TOP_HEIGHT: i32 = 4;
const FRAG_BOTTOM_HEIGHT: i32 = 3;
/// The markers each side of the viewer's own frags.
const MARK_LEFT: u8 = 16;
const MARK_RIGHT: u8 = 17;
/// `Sbar_DrawFace`: full health, the health each face stands for.
const FULL_HEALTH: i32 = 100;
const HEALTH_PER_FACE: i32 = 20;
const FACES: i32 = 5;
/// `Sbar_ColorForMap`: the colour rows held to 0 to 13, sixteen colours a row and 8 into it.
const MAX_COLOR_ROW: i32 = 13;
const COLOR_ROW: i32 = 16;
const MAP_COLOR_OFFSET: i32 = 8;
/// The solo scoreboard's time.
const SOLO_TIME_X: i32 = 184;
const SOLO_TIME_Y: i32 = 4;
/// Seconds a minute, and a decimal digit's base.
const MINUTE: i32 = 60;
const DECIMAL: i32 = 10;
/// The spectator's lines on the score bar, centred on 160.
const BAR_CENTRE: i32 = 160;
const SPECTATOR_Y: i32 = 4;
const SPECTATOR_HINT_Y: i32 = 12;
const SPECTATOR_HINT_NUDGE: i32 = 4;
/// "`160-7*8`": half of `SPECTATOR MODE`'s characters, before it.
const SPECTATOR_HALF: usize = 7;
/// "`160-14*8+4`": half of the AutoCamera hint's characters, before it.
const SPECTATOR_HINT_HALF: usize = 14;
const TRACKING_Y: i32 = -8;
/// `%-.13s`: the tracked player's name's most characters.
const TRACKED_NAME: usize = 13;
/// `strncpy (team, ..., 4)` and `char t[16+1]`: a team's characters shown and kept.
const TEAM_SHOWN: usize = 4;
const TEAM_KEPT: usize = 16;
/// `if (p < 0 || p > 999) p = 999;`: the most a ping shows, and a team's lowest to start.
const MAX_PING: i32 = 999;
/// The loss above which it is drawn in the other characters.
const HIGH_LOSS: i32 = 25;
/// `realtime - cl.last_ping_request > 2`: seconds between `pings` requests.
const PING_INTERVAL: f64 = 2.0;
/// The `pings` command.
const PINGS: &[u8] = b"pings";
/// `Draw_Alt_String`'s `| 0x80`.
const ALT_CHARACTERS: u8 = 0x80;
/// The overlays' first row, and how far above the bottom they stop.
const OVERLAY_TOP: i32 = 24;
const OVERLAY_BOTTOM: i32 = 10;
/// The team overlay's left edge and columns.
const TEAM_X: i32 = 36;
const TEAM_NAME_X: i32 = 104;
const TEAM_TOTAL_X: i32 = 144;
const TEAM_PLAYERS_X: i32 = 192;
const TEAM_MARK_RIGHT_X: i32 = 136;
/// The deathmatch overlay's left edge with and without teams, and its columns.
const DM_TEAMS_X: i32 = 4;
const DM_X: i32 = 16;
const DM_LOSS_X: i32 = 32;
const DM_SPECTATOR_X: i32 = 40;
const DM_TIME_X: i32 = 64;
const DM_BLOCK_X: i32 = 104;
const DM_FRAGS_X: i32 = 112;
const DM_MARK_RIGHT_X: i32 = 136;
const DM_TEAM_X: i32 = 152;
const DM_TEAM_WIDTH: i32 = 40;
const DM_BLOCK_WIDTH: i32 = 40;
const DM_BLOCK_HEIGHT: i32 = 4;
const DM_SQUISHED_TOP: i32 = 3;
/// A row of the overlays, ten pixels or eight in a large game.
const ROW: i32 = 10;
const SQUISHED_ROW: i32 = 8;
/// The small scoreboard: its left edge, its blocks, the teams' separator and columns.
const MINI_X: i32 = 324;
const MINI_BLOCK_WIDTH: i32 = 40;
const MINI_TOP_HEIGHT: i32 = 3;
const MINI_BOTTOM_HEIGHT: i32 = 4;
/// "`Draw_Fill ( x, y+4, 40, 4, bottom)`": the bottom colour's offset down the row.
const MINI_BOTTOM_Y: i32 = 4;
/// "`Draw_Character ( x + 32, y, 17)`": the right mark of the viewer's row.
const MINI_MARK_RIGHT_X: i32 = 32;
const MINI_NAME_X: i32 = 48;
const MINI_SEPARATOR_X: i32 = 208;
const MINI_SEPARATOR: u8 = 14;
const MINI_SEPARATOR_STOP: i32 = 6;
const MINI_TEAMS_X: i32 = 16;
const MINI_TEAM_TOTAL_X: i32 = 40;
const MINI_TEAM_MARK_RIGHT_X: i32 = 32;
const MINI_LEAST_LINES: i32 = 3;
/// `char name[16+1]`: the small scoreboard's names' most characters.
const MINI_NAME: usize = 16;
/// The pictures the overlays draw.
const RANKING: &str = "gfx/ranking.lmp";
const FINALE: &str = "gfx/finale.lmp";
const FINALE_Y: i32 = 16;
/// The headers of the overlays, id's characters 29 to 31 their rules.
const TEAM_HEADER: &[u8] = b"low/avg/high team total players";
const TEAM_RULE: &[u8] = b"\x1d\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1f \x1d\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1e\x1e\x1f";
const DM_TEAMS_HEADER: &[u8] = b"ping pl time frags team name";
const DM_TEAMS_RULE: &[u8] = b"\x1d\x1e\x1e\x1f \x1d\x1f \x1d\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1f \x1d\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1f";
const DM_HEADER: &[u8] = b"ping pl time frags name";
const DM_RULE: &[u8] = b"\x1d\x1e\x1e\x1f \x1d\x1f \x1d\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1f \x1d\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1e\x1f";
/// `%5i`'s and `%4i`'s columns.
const TOTAL_COLUMNS: usize = 5;
const TIME_COLUMNS: usize = 4;
/// A spectator's frags while the overlay sorts them, "`cl.players[i].frags = -999;`".
const SPECTATOR_FRAGS: i32 = -999;

/// Whether the bar is solid or drawn over a view that fills the screen, `headsup =
/// !(cl_sbar.value || scr_viewsize.value<100)` (QW-16.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sbar {
    /// `cl_sbar 1` or a view size below 100: the backgrounds drawn, the view above them.
    Solid,
    /// `cl_sbar 0`, id's default, at a view size of 100 or more: no backgrounds, the view
    /// the whole screen, the weapons and ammo down an edge.
    #[default]
    HeadsUp,
}

impl Sbar {
    /// The layout `cl_sbar` and the view size give (QW-16.1).
    #[must_use]
    pub fn of(cl_sbar: f32, viewsize: f32) -> Self {
        if cl_sbar != 0.0 || viewsize < FULL_VIEWSIZE {
            Self::Solid
        } else {
            Self::HeadsUp
        }
    }
}

/// The edge the heads-up weapons and ammo are at, `cl_hudswap` (QW-16.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HudSwap {
    /// `cl_hudswap 0`: the right.
    #[default]
    Right,
    /// The left.
    Left,
}

impl HudSwap {
    /// "`hudswap = cl_hudswap.value;`", the float stored in a `qboolean`, so toward zero.
    #[must_use]
    pub fn of(cl_hudswap: f32) -> Self {
        if float_to_int(cl_hudswap) == 0 {
            Self::Right
        } else {
            Self::Left
        }
    }

    /// The left edge of a heads-up piece `width` wide on a layer `screen_width` wide, `left`
    /// in from the edge on the left (`(hudswap) ? left : (vid.width-width)`).
    const fn x(self, screen_width: i32, width: i32, left: i32) -> i32 {
        match self {
            Self::Left => left,
            Self::Right => screen_width.saturating_sub(width),
        }
    }
}

/// The spectator's camera, `autocam` and `spec_track` (`cl_cam.c`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Autocam {
    /// `CAM_NONE`: flying free.
    #[default]
    Free,
    /// `CAM_TRACK`: following the player in this slot.
    Track(usize),
}

/// `largegame`: whether the deathmatch overlay ran off the screen once, after which its rows
/// are eight pixels apart and never ten again (QW-16.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rows {
    /// Ten apart.
    #[default]
    Spaced,
    /// Eight apart, the shirt's block a pixel lower and shorter.
    Squished,
}

impl Rows {
    /// The rows' spacing, `skip`.
    const fn skip(self) -> i32 {
        match self {
            Self::Spaced => ROW,
            Self::Squished => SQUISHED_ROW,
        }
    }
}

/// What the scoreboard keeps between frames (QW-16.7): `largegame`, and `cl.last_ping_request`
/// with whether a `pings` request is due to be sent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Board {
    /// `largegame`, which nothing sets back.
    pub rows: Rows,
    /// `cl.last_ping_request`, `realtime` when `pings` was last asked for.
    pub last_ping_request: f64,
    /// Whether this frame's overlay asked for the pings, for the client to send.
    pub pings: PingRequest,
}

/// Whether the overlay asked the server for everyone's ping this frame (QW-16.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PingRequest {
    /// Not this frame.
    #[default]
    None,
    /// `clc_stringcmd` `pings`, to send.
    Due,
}

impl Board {
    /// `CL_ClearState`'s new `cl`: no ping asked for yet; `largegame`, a static, stays.
    #[must_use]
    pub const fn cleared(self) -> Self {
        Self {
            rows: self.rows,
            last_ping_request: 0.0,
            pings: PingRequest::None,
        }
    }

    /// Takes the `pings` request, if the overlay made one this frame.
    pub fn take_pings(&mut self) -> Option<&'static [u8]> {
        match core::mem::take(&mut self.pings) {
            PingRequest::Due => Some(PINGS),
            PingRequest::None => None,
        }
    }
}

/// One player as the bar reads it, `player_info_t` (QW-14.4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BarPlayer {
    /// `name`, its first 15 characters, empty for a free slot.
    pub name: Vec<u8>,
    /// `frags`.
    pub frags: i32,
    /// `topcolor` and `bottomcolor`, each the `atoi` of its userinfo key.
    pub colors: [i32; 2],
    /// `ping`.
    pub ping: i32,
    /// `pl`, the packet loss.
    pub pl: i32,
    /// `entertime`.
    pub entertime: f32,
    /// `spectator`.
    pub role: Role,
    /// The userinfo's `team`.
    pub team: Vec<u8>,
}

/// What QuakeWorld's bar reads of the client (QW-16).
#[derive(Clone, Debug, PartialEq)]
pub struct QuakeWorldBar<'a> {
    /// `cl.time`.
    pub time: f32,
    /// `realtime`.
    pub realtime: f64,
    /// `cl.stats`.
    pub stats: &'a [i32; 32],
    /// `cl.item_gettime`.
    pub item_gettime: &'a [f32; 32],
    /// `cl.faceanimtime`.
    pub faceanimtime: f32,
    /// `cl.players`.
    pub players: &'a [BarPlayer],
    /// `cl.playernum`.
    pub playernum: PlayerNum,
    /// `cl.spectator`.
    pub role: Role,
    /// `autocam` and `spec_track`.
    pub autocam: Autocam,
    /// `atoi(Info_ValueForKey(cl.serverinfo, "teamplay"))`.
    pub teamplay: i32,
    /// `cl.intermission`.
    pub intermission: i32,
    /// `cl.completed_time`, an int.
    pub completed_time: i32,
    /// `sb_showscores`.
    pub showscores: Scores,
    /// `sb_showteamscores`.
    pub showteamscores: Scores,
    /// `sb_lines`.
    pub lines: i32,
    /// `cl_sbar` with the view size.
    pub sbar: Sbar,
    /// `cl_hudswap`.
    pub hudswap: HudSwap,
    /// `vid.width` and `vid.height`, the 2D layer.
    pub screen: [i32; 2],
}

/// `Sbar_ColorForMap`: "`m = (m < 0) ? 0 : ((m > 13) ? 13 : m); m *= 16; return m + 8;`".
const fn color_for_map(m: i32) -> i32 {
    let row = if m < 0 {
        0
    } else if m > MAX_COLOR_ROW {
        MAX_COLOR_ROW
    } else {
        m
    };
    row.saturating_mul(COLOR_ROW)
        .saturating_add(MAP_COLOR_OFFSET)
}

/// A count of bytes as a column offset in pixels.
fn columns(n: usize) -> i32 {
    i32::try_from(n)
        .unwrap_or(i32::MAX)
        .saturating_mul(CHAR_SIZE)
}

/// The first `n` bytes of `text`, as `strncpy` with a terminator at `n` keeps them.
fn first(text: &[u8], n: usize) -> &[u8] {
    text.get(..n.min(text.len())).unwrap_or_default()
}

/// `sprintf ("%Ni", value)` of `width`.
fn formatted(value: i32, width: usize) -> Vec<u8> {
    format!("{value:width$}").into_bytes()
}

/// The 2D layer's pieces as `Draw_Pic`, `Draw_Character` and the rest place them.
struct Out {
    items: Vec<Placed>,
    /// `vid.height - SBAR_HEIGHT`, the bar's top.
    bar_top: i32,
}

impl Out {
    fn push(&mut self, item: HudItem) {
        self.items.push(Placed {
            anchor: Anchor::Screen,
            item,
        });
    }

    /// `Draw_Pic` and `Draw_TransPic`.
    fn pic(&mut self, name: &str, x: i32, y: i32) {
        self.push(HudItem::Pic {
            name: name.to_owned(),
            x,
            y,
        });
    }

    /// `Draw_Character`.
    fn char(&mut self, x: i32, y: i32, ch: u8) {
        self.push(HudItem::Char { x, y, ch });
    }

    /// `Draw_String`.
    fn string(&mut self, x: i32, y: i32, text: &[u8]) {
        for (i, &ch) in text.iter().enumerate() {
            self.char(x.saturating_add(columns(i)), y, ch);
        }
    }

    /// `Draw_Alt_String`: "`Draw_Character (x, y, (*str) | 0x80);`".
    fn alt_string(&mut self, x: i32, y: i32, text: &[u8]) {
        for (i, &ch) in text.iter().enumerate() {
            self.char(x.saturating_add(columns(i)), y, ch | ALT_CHARACTERS);
        }
    }

    /// `Draw_Fill`.
    fn fill(&mut self, [x, y, w, h]: [i32; 4], color: i32) {
        self.push(HudItem::Fill { x, y, w, h, color });
    }

    /// `Sbar_DrawPic` and `Sbar_DrawTransPic`: "`Draw_Pic (x /* + ((vid.width - 320)>>1) */,
    /// y + (vid.height-SBAR_HEIGHT), pic);`", not centred.
    fn bar_pic(&mut self, name: &str, x: i32, y: i32) {
        self.pic(name, x, y.saturating_add(self.bar_top));
    }

    /// `Sbar_DrawSubPic`: the part `src` (`srcx, srcy, width, height`) of a picture.
    fn bar_sub_pic(&mut self, name: &str, x: i32, y: i32, src: [i32; 4]) {
        self.push(HudItem::SubPic {
            name: name.to_owned(),
            x,
            y: y.saturating_add(self.bar_top),
            src,
        });
    }

    /// `Sbar_DrawCharacter`: four right of `x`.
    fn bar_char(&mut self, x: i32, y: i32, ch: u8) {
        self.char(
            x.saturating_add(BAR_CHAR_NUDGE),
            y.saturating_add(self.bar_top),
            ch,
        );
    }

    /// `Sbar_DrawString`.
    fn bar_string(&mut self, x: i32, y: i32, text: &[u8]) {
        self.string(x, y.saturating_add(self.bar_top), text);
    }

    /// `Sbar_DrawNum`: the last `digits` digits of `num`, right-aligned, red for
    /// [`NumberColor::Red`].
    fn bar_number(&mut self, x: i32, y: i32, num: i32, color: NumberColor) {
        let text = num.to_string().into_bytes();
        let shown = text
            .get(text.len().saturating_sub(NUMBER_DIGITS)..)
            .unwrap_or_default();
        let missing = i32::try_from(NUMBER_DIGITS.saturating_sub(shown.len())).unwrap_or(0);
        let mut x = x.saturating_add(missing.saturating_mul(HUD_NUM_WIDTH));
        let prefix = match color {
            NumberColor::Red => "anum_",
            NumberColor::Normal => "num_",
        };
        for &c in shown {
            let name = if c == b'-' {
                format!("{prefix}minus")
            } else {
                format!("{prefix}{}", char::from(c))
            };
            self.bar_pic(&name, x, y);
            x = x.saturating_add(HUD_NUM_WIDTH);
        }
    }

    /// The first three characters of `"%3i"` of `num` from `x`, a column apart, as
    /// `Draw_Character (x, y, num[0])` and the next two draw them.
    fn three(&mut self, x: i32, y: i32, num: i32) {
        for (i, &ch) in formatted(num, NUMBER_DIGITS)
            .iter()
            .take(NUMBER_DIGITS)
            .enumerate()
        {
            self.char(x.saturating_add(columns(i)), y, ch);
        }
    }
}

/// A team of `Sbar_SortTeams`, `team_t`.
#[derive(Clone, Debug, PartialEq)]
struct Team {
    team: Vec<u8>,
    frags: i32,
    players: i32,
    plow: i32,
    phigh: i32,
    ptotal: i32,
}

impl QuakeWorldBar<'_> {
    /// `Sbar_Draw` (QW-16.1 to QW-16.9): the bar, the overlays the keys and the health ask
    /// for, the backtile right of a solid bar and the small scoreboard, in id's order.
    #[must_use]
    pub fn status_bar(&self, board: &mut Board) -> Vec<Placed> {
        let [width, height] = self.screen;
        let mut out = Out {
            items: Vec::new(),
            bar_top: height.saturating_sub(HUD_SBAR_HEIGHT),
        };
        let health = self.stats[stat::HEALTH];
        let tracking = match self.autocam {
            Autocam::Track(slot) => Some(slot),
            Autocam::Free => None,
        };
        if self.lines > HUD_SBAR_HEIGHT {
            if self.role == Role::Player || tracking.is_some() {
                self.inventory(&mut out);
            }
            if self.sbar == Sbar::Solid || width < WIDE {
                self.frags(&mut out);
            }
        }
        if self.lines > 0 {
            match (self.role, tracking) {
                (Role::Spectator, None) => {
                    out.bar_pic("scorebar", 0, 0);
                    out.bar_string(
                        BAR_CENTRE.saturating_sub(columns(SPECTATOR_HALF)),
                        SPECTATOR_Y,
                        b"SPECTATOR MODE",
                    );
                    out.bar_string(
                        BAR_CENTRE
                            .saturating_sub(columns(SPECTATOR_HINT_HALF))
                            .saturating_add(SPECTATOR_HINT_NUDGE),
                        SPECTATOR_HINT_Y,
                        b"Press [ATTACK] for AutoCamera",
                    );
                }
                (Role::Spectator, Some(slot)) => {
                    self.main_area(&mut out, health);
                    let name = self.players.get(slot).map_or(&[][..], |p| &p.name);
                    let mut text = b"Tracking ".to_vec();
                    text.extend_from_slice(first(name, TRACKED_NAME));
                    text.extend_from_slice(b", [JUMP] for next");
                    out.bar_string(0, TRACKING_Y, &text);
                }
                (Role::Player, _) => self.main_area(&mut out, health),
            }
        }
        if health <= 0 && self.role == Role::Player {
            if self.teamplay > 0 && self.showscores == Scores::Hidden {
                self.team_overlay(&mut out, board);
            } else {
                self.deathmatch_overlay(&mut out, board, 0);
            }
        } else if self.showscores == Scores::Shown {
            self.deathmatch_overlay(&mut out, board, 0);
        } else if self.showteamscores == Scores::Shown {
            self.team_overlay(&mut out, board);
        }
        if width > BAR_WIDTH && self.sbar == Sbar::Solid {
            out.push(HudItem::TileClear {
                x: BAR_WIDTH,
                y: height.saturating_sub(self.lines),
                w: width.saturating_sub(BAR_WIDTH),
                h: self.lines,
            });
        }
        if self.lines > 0 {
            self.mini_deathmatch_overlay(&mut out);
        }
        out.items
    }

    /// `Sbar_IntermissionOverlay` (QW-16.10): the team scores in a team game unless the
    /// scores are asked for, else the deathmatch overlay.
    #[must_use]
    pub fn intermission_overlay(&self, board: &mut Board) -> Vec<Placed> {
        let mut out = Out {
            items: Vec::new(),
            bar_top: self.screen[1].saturating_sub(HUD_SBAR_HEIGHT),
        };
        if self.teamplay > 0 && self.showscores == Scores::Hidden {
            self.team_overlay(&mut out, board);
        } else {
            self.deathmatch_overlay(&mut out, board, 0);
        }
        out.items
    }

    /// `Sbar_FinaleOverlay` (QW-16.10): `gfx/finale.lmp` centred at y 16.
    #[must_use]
    pub fn finale_overlay() -> Vec<Placed> {
        vec![Placed {
            anchor: Anchor::Screen,
            item: HudItem::Lmp {
                path: FINALE.to_owned(),
                x: LmpX::Centred,
                y: FINALE_Y,
            },
        }]
    }

    /// The main area's solo scoreboard or bar: "`if (sb_showscores || cl.stats[STAT_HEALTH] <=
    /// 0) Sbar_SoloScoreboard (); else Sbar_DrawNormal ();`".
    fn main_area(&self, out: &mut Out, health: i32) {
        if self.showscores == Scores::Shown || health <= 0 {
            self.solo_scoreboard(out);
        } else {
            self.normal(out);
        }
    }

    /// `cl.stats[STAT_ITEMS]`.
    fn items(&self) -> i32 {
        self.stats.get(STAT_ITEMS).copied().unwrap_or(0)
    }

    /// `Sbar_SoloScoreboard` (QW-16.4): the score bar and "`Time :%3i:%i%i`" of `cl.time`.
    fn solo_scoreboard(&self, out: &mut Out) {
        out.bar_pic("scorebar", 0, 0);
        // "`minutes = cl.time / 60; seconds = cl.time - 60*minutes;`", each stored in an int.
        let minutes = float_to_int(self.time / int_to_float(MINUTE));
        let seconds = float_to_int(self.time - int_to_float(MINUTE.saturating_mul(minutes)));
        let tens = seconds.checked_div(DECIMAL).unwrap_or(0);
        let units = seconds.saturating_sub(DECIMAL.saturating_mul(tens));
        let text = format!("Time :{minutes:3}:{tens}{units}");
        out.bar_string(SOLO_TIME_X, SOLO_TIME_Y, text.as_bytes());
    }

    /// `Sbar_DrawInventory`'s `flashon` of weapon `i` (QW-16.3): negative times held at 0.
    fn flashon(&self, i: u32) -> Flash {
        let gettime = self
            .item_gettime
            .get(usize::try_from(i).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0.0);
        let flashon = float_to_int((self.time - gettime) * FLASH_RATE).max(0);
        if flashon >= HUD_FLASH_FRAMES {
            if self.stats[stat::ACTIVEWEAPON] == IT_SHOTGUN.wrapping_shl(i) {
                Flash::Active
            } else {
                Flash::Owned
            }
        } else {
            Flash::from_index(
                flashon
                    .checked_rem(FLASH_CYCLE)
                    .unwrap_or(0)
                    .saturating_add(2),
            )
        }
    }

    /// `Sbar_DrawInventory` (QW-16.3).
    fn inventory(&self, out: &mut Out) {
        let [width, height] = self.screen;
        let items = self.items();
        if self.sbar == Sbar::Solid {
            out.bar_pic("ibar", 0, INVENTORY_Y);
        }
        for (i, weapon) in (0_i32..).zip(HUD_WEAPONS) {
            let bit = u32::try_from(i).unwrap_or(0);
            if items & IT_SHOTGUN.wrapping_shl(bit) == 0 {
                continue;
            }
            let name = self.flashon(bit).picture(weapon);
            match self.sbar {
                Sbar::HeadsUp => {
                    if i != 0 || height > TALL {
                        let [w, h] = HEADSUP_WEAPON_SIZE;
                        let y = HEADSUP_WEAPONS_Y
                            .saturating_sub(WEAPONS.saturating_sub(i).saturating_mul(ITEM_SPACING));
                        let x = self.hudswap.x(width, w, 0);
                        out.bar_sub_pic(&name, x, y, [0, 0, w, h]);
                    }
                }
                Sbar::Solid => {
                    out.bar_pic(&name, i.saturating_mul(WEAPON_SPACING), INVENTORY_ICONS_Y);
                }
            }
        }
        for i in 0..AMMO_KINDS {
            let value = self
                .stats
                .get(stat::SHELLS.saturating_add(usize::try_from(i).unwrap_or(0)))
                .copied()
                .unwrap_or(0);
            let num = formatted(value, NUMBER_DIGITS);
            match self.sbar {
                Sbar::HeadsUp => {
                    let [w, h] = HEADSUP_AMMO_SIZE;
                    let y =
                        INVENTORY_Y.saturating_sub(AMMO_KINDS.saturating_sub(i).saturating_mul(h));
                    let src_x =
                        HEADSUP_AMMO_LEFT.saturating_add(i.saturating_mul(HEADSUP_AMMO_STEP));
                    out.bar_sub_pic("ibar", self.hudswap.x(width, w, 0), y, [src_x, 0, w, h]);
                    for (d, &c) in num.iter().take(NUMBER_DIGITS).enumerate() {
                        if c == b' ' {
                            continue;
                        }
                        // `(hudswap) ? 3 : (vid.width-39)`, then 11 and 31, 19 and 23.
                        let x = self
                            .hudswap
                            .x(width, HEADSUP_AMMO_TEXT, HEADSUP_AMMO_LEFT)
                            .saturating_add(columns(d));
                        out.bar_char(x, y, small_digit(c));
                    }
                }
                Sbar::Solid => {
                    for (d, &c) in num.iter().take(NUMBER_DIGITS).enumerate() {
                        if c == b' ' {
                            continue;
                        }
                        let column = AMMO_COLUMNS
                            .saturating_mul(i)
                            .saturating_add(i32::try_from(d).unwrap_or(0))
                            .saturating_add(1);
                        let x = column.saturating_mul(CHAR_SIZE).saturating_sub(2);
                        out.bar_char(x, INVENTORY_Y, small_digit(c));
                    }
                }
            }
        }
        // "`flashon = 0;`": the items and sigils are drawn whatever their time.
        for (i, item) in (0_i32..).zip(ITEMS) {
            let bit = ITEM_FIRST_BIT.saturating_add(u32::try_from(i).unwrap_or(0));
            if items & 1_i32.wrapping_shl(bit) != 0 {
                let x = ITEMS_X.saturating_add(i.saturating_mul(ITEM_SPACING));
                out.bar_pic(item, x, INVENTORY_ICONS_Y);
            }
        }
        for i in 0..SIGILS {
            if items & 1_i32.wrapping_shl(SIGIL_FIRST_BIT.saturating_add(i)) != 0 {
                let n = i32::try_from(i).unwrap_or(0);
                let x = SIGILS_X.saturating_add(n.saturating_mul(CHAR_SIZE));
                out.bar_pic(
                    &format!("sb_sigil{}", n.saturating_add(1)),
                    x,
                    INVENTORY_ICONS_Y,
                );
            }
        }
    }

    /// `Sbar_SortFrags (includespec)` (QW-16.5): the slots with a name, spectators only when
    /// `spectators` is [`Role::Spectator`], by frags descending, a stable bubble sort; a
    /// spectator's frags taken as -999.
    fn sort_frags(&self, spectators: Role) -> Vec<(usize, i32)> {
        let mut order: Vec<(usize, i32)> = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                !p.name.is_empty() && (p.role == Role::Player || spectators == Role::Spectator)
            })
            .map(|(k, p)| {
                let frags = match p.role {
                    Role::Spectator => SPECTATOR_FRAGS,
                    Role::Player => p.frags,
                };
                (k, frags)
            })
            .collect();
        let n = order.len();
        for i in 0..n {
            for j in 0..n.saturating_sub(1).saturating_sub(i) {
                let (Some(&(_, a)), Some(&(_, b))) = (order.get(j), order.get(j.saturating_add(1)))
                else {
                    break;
                };
                if a < b {
                    order.swap(j, j.saturating_add(1));
                }
            }
        }
        order
    }

    /// `Sbar_SortTeams` (QW-16.8): no teams unless `teamplay`; else each team of a player
    /// with a name, not a spectator, by its first 16 characters, with its frags, players and
    /// pings, ordered by frags.
    fn sort_teams(&self) -> Vec<Team> {
        let mut teams: Vec<Team> = Vec::new();
        if self.teamplay == 0 {
            return teams;
        }
        for s in self.players {
            if s.name.is_empty() || s.role == Role::Spectator {
                continue;
            }
            let t = first(&s.team, TEAM_KEPT);
            if t.is_empty() {
                continue;
            }
            // "`find his team in the list`", else "`must add him`", starting from nothing.
            let j = teams
                .iter()
                .position(|team| team.team == t)
                .unwrap_or_else(|| {
                    teams.push(Team {
                        team: t.to_vec(),
                        frags: 0,
                        players: 0,
                        plow: MAX_PING,
                        phigh: 0,
                        ptotal: 0,
                    });
                    teams.len().saturating_sub(1)
                });
            let Some(team) = teams.get_mut(j) else {
                continue;
            };
            team.frags = team.frags.wrapping_add(s.frags);
            team.players = team.players.saturating_add(1);
            team.plow = team.plow.min(s.ping);
            team.phigh = team.phigh.max(s.ping);
            team.ptotal = team.ptotal.wrapping_add(s.ping);
        }
        // "`good 'ol bubble sort`": each place swapped with any later team of more frags.
        let n = teams.len();
        for i in 0..n.saturating_sub(1) {
            for j in i.saturating_add(1)..n {
                let (Some(a), Some(b)) = (teams.get(i), teams.get(j)) else {
                    break;
                };
                if a.frags < b.frags {
                    teams.swap(i, j);
                }
            }
        }
        teams
    }

    /// The viewer's team as the overlays compare it, its first 16 characters.
    fn own_team(&self) -> &[u8] {
        self.players
            .get(self.playernum.index())
            .map_or(&[][..], |p| first(&p.team, TEAM_KEPT))
    }

    /// `Sbar_DrawFrags` (QW-16.5): the top four players' colours and frags above the bar.
    fn frags(&self, out: &mut Out) {
        let mut x = FRAGS_COLUMN;
        let y = out.bar_top.saturating_sub(FRAGS_ABOVE);
        for (k, _) in self.sort_frags(Role::Player).into_iter().take(FRAG_BLOCKS) {
            let Some(s) = self.players.get(k) else {
                continue;
            };
            let [top, bottom] = s.colors.map(color_for_map);
            let block_x = x.saturating_mul(CHAR_SIZE).saturating_add(FRAG_BLOCK_X);
            out.fill([block_x, y, FRAG_BLOCK_WIDTH, FRAG_TOP_HEIGHT], top);
            out.fill(
                [
                    block_x,
                    y.saturating_add(FRAG_TOP_HEIGHT),
                    FRAG_BLOCK_WIDTH,
                    FRAG_BOTTOM_HEIGHT,
                ],
                bottom,
            );
            let num = formatted(s.frags, NUMBER_DIGITS);
            for (d, &ch) in num.iter().take(NUMBER_DIGITS).enumerate() {
                let column = x
                    .saturating_add(1)
                    .saturating_add(i32::try_from(d).unwrap_or(0));
                out.bar_char(column.saturating_mul(CHAR_SIZE), INVENTORY_Y, ch);
            }
            if k == self.playernum.index() {
                out.bar_char(
                    x.saturating_mul(CHAR_SIZE).saturating_add(2),
                    INVENTORY_Y,
                    MARK_LEFT,
                );
                let right = x
                    .saturating_add(FRAG_BLOCK_COLUMNS)
                    .saturating_mul(CHAR_SIZE)
                    .saturating_sub(BAR_CHAR_NUDGE);
                out.bar_char(right, INVENTORY_Y, MARK_RIGHT);
            }
            x = x.saturating_add(FRAG_BLOCK_COLUMNS);
        }
    }

    /// `Sbar_DrawFace` (QW-16.2).
    fn face(&self, out: &mut Out) {
        let items = self.items();
        let both = IT_INVISIBILITY | IT_INVULNERABILITY;
        let name = if items & both == both {
            "face_inv2".to_owned()
        } else if items & IT_QUAD != 0 {
            "face_quad".to_owned()
        } else if items & IT_INVISIBILITY != 0 {
            "face_invis".to_owned()
        } else if items & IT_INVULNERABILITY != 0 {
            "face_invul2".to_owned()
        } else {
            let health = self.stats[stat::HEALTH];
            let most = FACES.saturating_sub(1);
            // The main area draws the face only with health above 0.
            let f = if health >= FULL_HEALTH {
                most
            } else {
                health
                    .checked_div(HEALTH_PER_FACE)
                    .unwrap_or(0)
                    .clamp(0, most)
            };
            let n = FACES.saturating_sub(f);
            if self.time <= self.faceanimtime {
                format!("face_p{n}")
            } else {
                format!("face{n}")
            }
        };
        out.bar_pic(&name, FACE_X, 0);
    }

    /// `Sbar_DrawNormal` (QW-16.2): the bar's picture when solid, then the armour, the face,
    /// the health and the ammo.
    fn normal(&self, out: &mut Out) {
        let items = self.items();
        let stats = self.stats;
        if self.sbar == Sbar::Solid {
            out.bar_pic("sbar", 0, 0);
        }
        if items & IT_INVULNERABILITY != 0 {
            out.bar_number(ARMOR_X, 0, INVULNERABLE_ARMOR, NumberColor::Red);
            out.bar_pic("disc", 0, 0);
        } else {
            let armor = stats[stat::ARMOR];
            out.bar_number(
                ARMOR_X,
                0,
                armor,
                NumberColor::warning(armor, HUD_LOW_ARMOR),
            );
            let armor_pic = [IT_ARMOR3, IT_ARMOR2, IT_ARMOR1]
                .into_iter()
                .zip(["sb_armor3", "sb_armor2", "sb_armor1"])
                .find(|(bit, _)| items & bit != 0);
            if let Some((_, name)) = armor_pic {
                out.bar_pic(name, 0, 0);
            }
        }
        self.face(out);
        let health = stats[stat::HEALTH];
        out.bar_number(
            HEALTH_X,
            0,
            health,
            NumberColor::warning(health, HUD_LOW_HEALTH),
        );
        let ammo_pic = [
            (IT_SHELLS, "sb_shells"),
            (IT_NAILS, "sb_nails"),
            (IT_ROCKETS, "sb_rocket"),
            (IT_CELLS, "sb_cells"),
        ]
        .into_iter()
        .find(|(bit, _)| items & bit != 0);
        if let Some((_, name)) = ammo_pic {
            out.bar_pic(name, AMMO_PIC_X, 0);
        }
        let ammo = stats[stat::AMMO];
        out.bar_number(AMMO_X, 0, ammo, NumberColor::warning(ammo, HUD_LOW_AMMO));
    }

    /// `Draw_Pic (160-pic->width/2, 0, pic)`: the ranking's title.
    fn ranking(out: &mut Out) {
        out.push(HudItem::Lmp {
            path: RANKING.to_owned(),
            x: LmpX::Around(BAR_CENTRE),
            y: 0,
        });
    }

    /// `Sbar_TeamOverlay` (QW-16.8): with no `teamplay` the deathmatch overlay; else the
    /// title, the teams' pings, names, frags and players, the viewer's marked, then the
    /// deathmatch overlay below them.
    fn team_overlay(&self, out: &mut Out, board: &mut Board) {
        if self.teamplay == 0 {
            self.deathmatch_overlay(out, board, 0);
            return;
        }
        let height = self.screen[1];
        Self::ranking(out);
        let x = TEAM_X;
        let mut y = OVERLAY_TOP;
        out.string(x, y, TEAM_HEADER);
        y = y.saturating_add(CHAR_SIZE);
        out.string(x, y, TEAM_RULE);
        y = y.saturating_add(CHAR_SIZE);
        let own = self.own_team();
        for tm in self.sort_teams() {
            if y > height.saturating_sub(OVERLAY_BOTTOM) {
                break;
            }
            let held = |p: i32| {
                if (0..=MAX_PING).contains(&p) {
                    p
                } else {
                    MAX_PING
                }
            };
            let pavg = if tm.players == 0 {
                MAX_PING
            } else {
                tm.ptotal.checked_div(tm.players).unwrap_or(MAX_PING)
            };
            let num = format!("{:3}/{:3}/{:3}", held(tm.plow), held(pavg), held(tm.phigh));
            out.string(x, y, num.as_bytes());
            out.string(
                x.saturating_add(TEAM_NAME_X),
                y,
                first(&tm.team, TEAM_SHOWN),
            );
            out.string(
                x.saturating_add(TEAM_TOTAL_X),
                y,
                &formatted(tm.frags, TOTAL_COLUMNS),
            );
            out.string(
                x.saturating_add(TEAM_PLAYERS_X),
                y,
                &formatted(tm.players, TOTAL_COLUMNS),
            );
            if own == tm.team.as_slice() {
                out.char(
                    x.saturating_add(TEAM_NAME_X).saturating_sub(CHAR_SIZE),
                    y,
                    MARK_LEFT,
                );
                out.char(x.saturating_add(TEAM_MARK_RIGHT_X), y, MARK_RIGHT);
            }
            y = y.saturating_add(CHAR_SIZE);
        }
        self.deathmatch_overlay(out, board, y.saturating_add(CHAR_SIZE));
    }

    /// `Sbar_DeathmatchOverlay (start)` (QW-16.6, QW-16.7): the pings asked for every two
    /// seconds; the title unless `start`; each player's ping, loss, minutes in the game,
    /// colours, frags, team and name from `start` or 24, until the screen's bottom, ten rows
    /// apart until a game once ran off it.
    fn deathmatch_overlay(&self, out: &mut Out, board: &mut Board, start: i32) {
        let height = self.screen[1];
        let skip = board.rows.skip();
        if self.realtime - board.last_ping_request > PING_INTERVAL {
            board.last_ping_request = self.realtime;
            board.pings = PingRequest::Due;
        }
        if start == 0 {
            Self::ranking(out);
        }
        let teams = self.teamplay != 0;
        let mut y = if start == 0 { OVERLAY_TOP } else { start };
        let x = if teams { DM_TEAMS_X } else { DM_X };
        let (header, rule) = if teams {
            (DM_TEAMS_HEADER, DM_TEAMS_RULE)
        } else {
            (DM_HEADER, DM_RULE)
        };
        out.string(x, y, header);
        y = y.saturating_add(CHAR_SIZE);
        out.string(x, y, rule);
        y = y.saturating_add(CHAR_SIZE);
        let name_x = if teams {
            x.saturating_add(DM_TEAM_X).saturating_add(DM_TEAM_WIDTH)
        } else {
            x.saturating_add(DM_TEAM_X)
        };
        for (k, _) in self.sort_frags(Role::Spectator) {
            if y > height.saturating_sub(OVERLAY_BOTTOM) {
                break;
            }
            let Some(s) = self.players.get(k) else {
                continue;
            };
            let ping = if (0..=MAX_PING).contains(&s.ping) {
                s.ping
            } else {
                MAX_PING
            };
            out.string(x, y, &formatted(ping, TIME_COLUMNS));
            let pl = formatted(s.pl, NUMBER_DIGITS);
            if s.pl > HIGH_LOSS {
                out.alt_string(x.saturating_add(DM_LOSS_X), y, &pl);
            } else {
                out.string(x.saturating_add(DM_LOSS_X), y, &pl);
            }
            if s.role == Role::Spectator {
                out.string(x.saturating_add(DM_SPECTATOR_X), y, b"(spectator)");
                out.string(name_x, y, &s.name);
                y = y.saturating_add(skip);
                continue;
            }
            // "`total = cl.completed_time - s->entertime;`" or "`realtime - s->entertime`",
            // stored in an int, then "`minutes = (int)total/60;`".
            let total = if self.intermission == 0 {
                double_to_int(self.realtime - f64::from(s.entertime))
            } else {
                float_to_int(int_to_float(self.completed_time) - s.entertime)
            };
            let minutes = total.checked_div(MINUTE).unwrap_or(0);
            out.string(
                x.saturating_add(DM_TIME_X),
                y,
                &formatted(minutes, TIME_COLUMNS),
            );
            let [top, bottom] = s.colors.map(color_for_map);
            let block_x = x.saturating_add(DM_BLOCK_X);
            match board.rows {
                Rows::Squished => out.fill(
                    [
                        block_x,
                        y.saturating_add(1),
                        DM_BLOCK_WIDTH,
                        DM_SQUISHED_TOP,
                    ],
                    top,
                ),
                Rows::Spaced => out.fill([block_x, y, DM_BLOCK_WIDTH, DM_BLOCK_HEIGHT], top),
            }
            out.fill(
                [
                    block_x,
                    y.saturating_add(DM_BLOCK_HEIGHT),
                    DM_BLOCK_WIDTH,
                    DM_BLOCK_HEIGHT,
                ],
                bottom,
            );
            out.three(x.saturating_add(DM_FRAGS_X), y, s.frags);
            if k == self.playernum.index() {
                out.char(block_x, y, MARK_LEFT);
                out.char(x.saturating_add(DM_MARK_RIGHT_X), y, MARK_RIGHT);
            }
            if teams {
                out.string(x.saturating_add(DM_TEAM_X), y, first(&s.team, TEAM_SHOWN));
            }
            out.string(name_x, y, &s.name);
            y = y.saturating_add(skip);
        }
        // "`we ran over the screen size, squish`".
        if y >= height.saturating_sub(OVERLAY_BOTTOM) {
            board.rows = Rows::Squished;
        }
    }

    /// `Sbar_MiniDeathmatchOverlay` (QW-16.9): on a layer 512 or wider with a bar, the
    /// players around the viewer beside the bar, and from 640 in a team game the teams.
    fn mini_deathmatch_overlay(&self, out: &mut Out) {
        let [width, height] = self.screen;
        if width < WIDE || self.lines == 0 {
            return;
        }
        let order = self.sort_frags(Role::Player);
        let teams = if width >= WIDER {
            self.sort_teams()
        } else {
            Vec::new()
        };
        let lines = i32::try_from(order.len()).unwrap_or(i32::MAX);
        if lines == 0 {
            return;
        }
        let mut y = height.saturating_sub(self.lines).saturating_sub(1);
        let numlines = self.lines.checked_div(CHAR_SIZE).unwrap_or(0);
        if numlines < MINI_LEAST_LINES {
            return;
        }
        // "`find us`": centred on the viewer, else from the top, kept within the list.
        let found = order
            .iter()
            .position(|&(k, _)| k == self.playernum.index())
            .and_then(|i| i32::try_from(i).ok());
        let mut i = found.map_or(0, |i| {
            i.saturating_sub(numlines.checked_div(2).unwrap_or(0))
        });
        if i > lines.saturating_sub(numlines) {
            i = lines.saturating_sub(numlines);
        }
        let i = usize::try_from(i.max(0)).unwrap_or(0);
        let x = MINI_X;
        let name_x = if self.teamplay != 0 {
            x.saturating_add(MINI_NAME_X).saturating_add(DM_TEAM_WIDTH)
        } else {
            x.saturating_add(MINI_NAME_X)
        };
        for &(k, _) in order.get(i..).unwrap_or_default() {
            if y >= height.saturating_sub(CHAR_SIZE).saturating_add(1) {
                break;
            }
            let Some(s) = self.players.get(k) else {
                continue;
            };
            let [top, bottom] = s.colors.map(color_for_map);
            out.fill(
                [x, y.saturating_add(1), MINI_BLOCK_WIDTH, MINI_TOP_HEIGHT],
                top,
            );
            out.fill(
                [
                    x,
                    y.saturating_add(MINI_BOTTOM_Y),
                    MINI_BLOCK_WIDTH,
                    MINI_BOTTOM_HEIGHT,
                ],
                bottom,
            );
            out.three(x.saturating_add(CHAR_SIZE), y, s.frags);
            if k == self.playernum.index() {
                out.char(x, y, MARK_LEFT);
                out.char(x.saturating_add(MINI_MARK_RIGHT_X), y, MARK_RIGHT);
            }
            if self.teamplay != 0 {
                out.string(x.saturating_add(MINI_NAME_X), y, first(&s.team, TEAM_SHOWN));
            }
            out.string(name_x, y, first(&s.name, MINI_NAME));
            y = y.saturating_add(CHAR_SIZE);
        }
        if width < WIDER || self.teamplay == 0 {
            return;
        }
        let x = x.saturating_add(MINI_SEPARATOR_X);
        let mut y = height.saturating_sub(self.lines);
        while y < height.saturating_sub(MINI_SEPARATOR_STOP) {
            out.char(x, y, MINI_SEPARATOR);
            y = y.saturating_add(2);
        }
        let x = x.saturating_add(MINI_TEAMS_X);
        let own = self.own_team();
        let mut y = height.saturating_sub(self.lines);
        for tm in teams {
            if y > height {
                break;
            }
            out.string(x, y, first(&tm.team, TEAM_SHOWN));
            out.string(
                x.saturating_add(MINI_TEAM_TOTAL_X),
                y,
                &formatted(tm.frags, TOTAL_COLUMNS),
            );
            if own == tm.team.as_slice() {
                out.char(x.saturating_sub(CHAR_SIZE), y, MARK_LEFT);
                out.char(x.saturating_add(MINI_TEAM_MARK_RIGHT_X), y, MARK_RIGHT);
            }
            y = y.saturating_add(CHAR_SIZE);
        }
    }
}

/// `18 + num[d] - '0'`: a character of `%3i` in the small yellow digits, C's int sum, so a
/// `-` is character 15.
const fn small_digit(c: u8) -> u8 {
    SMALL_DIGITS.wrapping_add(c).wrapping_sub(b'0')
}

#[cfg(test)]
mod tests;
