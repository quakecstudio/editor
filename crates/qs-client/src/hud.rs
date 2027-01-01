// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sbar.c, Sbar_Init, Sbar_DrawPic, Sbar_DrawCharacter, Sbar_DrawString, Sbar_itoa, Sbar_DrawNum, Sbar_SortFrags, Sbar_ColorForMap, Sbar_SoloScoreboard, Sbar_DrawScoreboard, Sbar_DrawInventory, Sbar_DrawFrags, Sbar_DrawFace, Sbar_Draw, Sbar_IntermissionNumber, Sbar_DeathmatchOverlay, Sbar_IntermissionOverlay, Sbar_FinaleOverlay
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/screen.c, SCR_CenterPrint, SCR_DrawCenterString, SCR_CheckDrawCenterString

//! The status bar, the scoreboards and the overlays, and the centre print
//! (`docs/spec/engine/hud.md`, HUD-1 to HUD-6), as a list of pictures, characters and fills
//! at the positions id draws them, for the renderer to put on the screen.
//!
//! Implements HUD-1 to HUD-6.

use qc_vm::convert::{float_to_int, int_to_float};

use crate::client::{MissionPack, MissionPacks, Score, Scores, stat};
use crate::console::ConsoleHold;
use crate::menu::Speck;
use crate::word_wrap::com_word_wrap;

/// `SBAR_HEIGHT` (HUD-1).
pub const HUD_SBAR_HEIGHT: i32 = 24;
/// `R_NetGraph`'s texture, "`NET_TIMINGS`" wide and "`NET_GRAPHHEIGHT`" high (QW-17.2).
pub const NET_GRAPH_SIZE: [usize; 2] = [256, 32];
/// A number picture's width (HUD-1.6).
pub const HUD_NUM_WIDTH: i32 = 24;
/// Armour at or below this is red (HUD-1.2).
pub const HUD_LOW_ARMOR: i32 = 25;
/// Health at or below this is red (HUD-1.2).
pub const HUD_LOW_HEALTH: i32 = 25;
/// Ammo at or below this is red (HUD-1.2).
pub const HUD_LOW_AMMO: i32 = 10;
/// The frames a picked-up weapon flashes for (HUD-1.4).
pub const HUD_FLASH_FRAMES: i32 = 10;
/// The most characters of a centre print line (HUD-3.2).
pub const HUD_CENTER_LINE_LENGTH: usize = 40;
/// `sizeof(scr_centerstring)`, the bytes a centre print is kept in with its ending zero, so
/// it keeps at most 1023 (HUD-3.1, RRE-5.2).
const RRE_CENTER_SIZE: usize = 1024;
/// The columns a centre print is wrapped at while `scr_usekfont` is set (RRE-5.2).
pub const RRE_CENTER_WRAP_COLUMNS: usize = 40;
/// `GAME_DEATHMATCH` (HUD-1).
pub const HUD_GAME_DEATHMATCH: i32 = 1;

const IT_SHOTGUN: i32 = 1;
const IT_GRENADE_LAUNCHER: i32 = 16;
const IT_SHELLS: i32 = 256;
const IT_NAILS: i32 = 512;
const IT_ROCKETS: i32 = 1024;
const IT_CELLS: i32 = 2048;
const IT_ARMOR1: i32 = 8192;
const IT_ARMOR2: i32 = 16384;
const IT_ARMOR3: i32 = 32768;
const IT_KEY1: i32 = 131_072;
const IT_KEY2: i32 = 262_144;
const IT_INVISIBILITY: i32 = 524_288;
const IT_INVULNERABILITY: i32 = 1_048_576;
const IT_QUAD: i32 = 4_194_304;

/// Rogue's item bits, `quakedef.h`'s `RIT_*` (HUD-5).
const RIT_SHELLS: i32 = 128;
const RIT_NAILS: i32 = 256;
const RIT_ROCKETS: i32 = 512;
const RIT_CELLS: i32 = 1024;
const RIT_LAVA_NAILGUN: i32 = 4096;
const RIT_ARMOR1: i32 = 8_388_608;
const RIT_ARMOR2: i32 = 16_777_216;
const RIT_ARMOR3: i32 = 33_554_432;
const RIT_LAVA_NAILS: i32 = 67_108_864;
const RIT_PLASMA_AMMO: i32 = 134_217_728;
const RIT_MULTI_ROCKETS: i32 = 268_435_456;
/// Rogue's powered-up weapons, `RIT_LAVA_NAILGUN << i`, and their pictures (HUD-5.1).
const ROGUE_WEAPONS: [&str; 5] = ["r_lava", "r_superlava", "r_gren", "r_multirock", "r_plasma"];
/// The slot of Rogue's first powered-up weapon in the inventory (HUD-5.1).
const ROGUE_WEAPON_FIRST_SLOT: i32 = 2;
/// Rogue's items, bits 29 and 30, in place of the sigils (HUD-5.2).
const ROGUE_ITEM_FIRST_BIT: u32 = 29;
const ROGUE_ITEMS: [&str; 2] = ["r_shield1", "r_agrav1"];
/// Rogue's team modes, `teamplay` above 3 and below 7 (HUD-5.4).
const ROGUE_TEAMS_ABOVE: f32 = 3.0;
const ROGUE_TEAMS_BELOW: f32 = 7.0;
/// Rogue's team colours over the face: their left edge, rows, size and the frags' columns
/// (HUD-5.4).
const TEAM_FILL_X: i32 = 113;
const TEAM_TOP_Y: i32 = 3;
const TEAM_BOTTOM_Y: i32 = 12;
const TEAM_FILL_WIDTH: i32 = 22;
const TEAM_FILL_HEIGHT: i32 = 9;
const TEAM_FRAGS_X: [i32; THREE_COLUMNS] = [109, 116, 123];
/// The colour row `Sbar_ColorForMap` gives a shirt of row 0, whose frags are drawn in the
/// small yellow digits (HUD-5.4).
const TEAM_PLAIN_TOP: i32 = color_for_map(0);

/// Hipnotic's weapons, `hipweapons`: the laser cannon, Mjolnir, the grenade launcher and the
/// proximity gun's bits (HUD-4.2).
const HIPNOTIC_WEAPON_BITS: [u32; 4] = [23, 7, 4, 16];
/// `hipweapons`' grenade launcher and proximity gun, which share the grenade launcher's slot
/// (HUD-4.3).
const HIPNOTIC_GRENADE: usize = 2;
const HIPNOTIC_PROXIMITY: usize = 3;
/// `HIT_PROXIMITY_GUN` (HUD-4.3).
const HIT_PROXIMITY_GUN: i32 = 65_536;
/// Hipnotic's weapon pictures, `hsb_weapons`' columns (HUD-4.2, HUD-4.3).
const HIPNOTIC_WEAPONS: [&str; 5] = ["laser", "mjolnir", "gren_prox", "prox_gren", "prox"];
/// The column of `hsb_weapons` drawn for the proximity gun with no grenade launcher (HUD-4.3).
const HIPNOTIC_PROXIMITY_ALONE: usize = 4;
/// Where the laser cannon and Mjolnir are drawn from, and the grenade launcher's slot
/// (HUD-4.2, HUD-4.3).
const HIPNOTIC_WEAPONS_X: i32 = 176;
const GRENADE_SLOT_X: i32 = 96;
/// Hipnotic's items, bits 24 and 25 (HUD-4.4).
const HIPNOTIC_ITEM_FIRST_BIT: u32 = 24;
const HIPNOTIC_ITEMS: [&str; 2] = ["sb_wsuit", "sb_eshld"];
/// Hipnotic's keys on the bar (HUD-4.1).
const HIPNOTIC_KEYS_X: i32 = 209;
const HIPNOTIC_KEY1_Y: i32 = 3;
const HIPNOTIC_KEY2_Y: i32 = 12;
/// Where both packs draw their two items (HUD-4.4, HUD-5.2).
const PACK_ITEMS_X: i32 = 288;

/// A console character's width and height in pixels.
pub(crate) const CHAR_SIZE: i32 = 8;
/// The bar's width, which its layout is in (HUD-1).
const BAR_WIDTH: i32 = 320;
/// The digits `Sbar_DrawNum` draws of the armour, health, ammo and intermission numbers.
const NUMBER_DIGITS: usize = 3;
/// The armour shown while invulnerable (HUD-1.2).
const INVULNERABLE_ARMOR: i32 = 666;
/// Where the status bar draws the armour, the face, the health, the ammo's picture and the
/// ammo (HUD-1.2, HUD-1.3).
const ARMOR_X: i32 = 24;
const FACE_X: i32 = 112;
const HEALTH_X: i32 = 136;
const AMMO_PIC_X: i32 = 224;
const AMMO_X: i32 = 248;
/// The inventory bar's top and its icons' (HUD-1.4).
const INVENTORY_Y: i32 = -24;
const INVENTORY_ICONS_Y: i32 = -16;
/// The weapons' spacing, and their flash: ten frames a second, cycling every five (HUD-1.4).
const WEAPON_SPACING: i32 = 24;
const FLASH_RATE: f32 = 10.0;
const FLASH_CYCLE: i32 = 5;
/// The ammo counts, each six characters apart (HUD-1.4).
const AMMO_KINDS: i32 = 4;
const AMMO_COLUMNS: i32 = 6;
/// The small yellow digits are characters 18 to 27 (HUD-1.4).
const SMALL_DIGITS: u8 = 18;
/// The items' first bit, `IT_KEY1`, and where they are drawn (HUD-1.4).
const ITEM_FIRST_BIT: u32 = 17;
const ITEMS_X: i32 = 192;
const ITEM_SPACING: i32 = 16;
/// The sigils' first bit, their count and where they are drawn (HUD-1.4).
const SIGIL_FIRST_BIT: u32 = 28;
const SIGILS: u32 = 4;
const SIGILS_X: i32 = BAR_WIDTH - 32;
/// `Sbar_DrawCharacter` draws 4 to the right (HUD-1.5).
const BAR_CHAR_NUDGE: i32 = 4;
/// How far left of its block's end the frag list's right marker is (HUD-1.5).
const FRAG_MARK_INSET: i32 = 4;
/// `Sbar_ColorForMap`'s offset into a colour row (HUD-1.5).
const MAP_COLOR_OFFSET: i32 = 8;
/// A player's colours: the top in the high nibble, the bottom in the low (HUD-1.5).
const TOP_COLOR_MASK: i32 = 0xf0;
const BOTTOM_COLOR_MASK: i32 = 0x0f;
const COLOR_ROW_SHIFT: i32 = 4;
/// `Sbar_DrawFrags`: the column of the first block and how far above the bar it is, the
/// blocks shown, each four columns wide, a block's offset, size and the markers around the
/// viewer's own (HUD-1.5).
const FRAGS_COLUMN: i32 = 23;
const FRAGS_ABOVE: i32 = 23;
const FRAG_BLOCKS: usize = 4;
const FRAG_BLOCK_COLUMNS: i32 = 4;
const FRAG_BLOCK_X: i32 = 10;
const FRAG_BLOCK_WIDTH: i32 = 28;
const FRAG_TOP_HEIGHT: i32 = 4;
const FRAG_BOTTOM_HEIGHT: i32 = 3;
const FRAG_MARK_LEFT: u8 = 16;
const FRAG_MARK_RIGHT: u8 = 17;
/// `Sbar_DrawFace`: full health, the health each face stands for, and the faces (HUD-1.3).
const FULL_HEALTH: i32 = 100;
const HEALTH_PER_FACE: i32 = 20;
const FACES: i32 = 5;
/// `Sbar_DrawScoreboard`: the rows' left edge and heights, the time's left edge and the level
/// name's centre (HUD-2.1).
const SCORE_X: i32 = 8;
const SCORE_ROW1_Y: i32 = 4;
const SCORE_ROW2_Y: i32 = 12;
const SCORE_TIME_X: i32 = 184;
const SCORE_LEVEL_CENTRE: i32 = 232;
/// Seconds a minute, and a decimal digit's base.
const MINUTE: f32 = 60.0;
const DECIMAL: i32 = 10;
/// `Sbar_DeathmatchOverlay`: the ranking picture's top, the first row, the blocks' size, the
/// names' offset, the row height and the viewer's marker (HUD-2.2).
const RANKING_Y: i32 = 8;
const RANKING_X: i32 = 80;
const RANKING_TOP: i32 = 40;
const RANKING_BLOCK_WIDTH: i32 = 40;
const RANKING_BLOCK_HEIGHT: i32 = 4;
const RANKING_NAME_X: i32 = 64;
const RANKING_ROW: i32 = 10;
const RANKING_MARK: u8 = 12;
/// `Sbar_IntermissionOverlay` and `Sbar_FinaleOverlay`'s layout (HUD-2.3).
const FINALE_Y: i32 = 16;
const COMPLETE_X: i32 = 64;
const COMPLETE_Y: i32 = 24;
const INTER_Y: i32 = 56;
const INTER_NUMBER_X: i32 = 160;
const INTER_TIME_Y: i32 = 64;
const INTER_COLON_X: i32 = 234;
const INTER_TENS_X: i32 = 246;
const INTER_UNITS_X: i32 = 266;
const INTER_SECRETS_Y: i32 = 104;
const INTER_MONSTERS_Y: i32 = 144;
const INTER_SLASH_X: i32 = 232;
const INTER_TOTAL_X: i32 = 240;
/// `SCR_DrawCenterString`: no limit on the characters, the lines that are drawn at 35% of the
/// height, and the top of a longer print (HUD-3.3).
const CENTER_UNLIMITED: i32 = 9999;
const CENTER_SHORT_LINES: usize = 4;
const CENTER_HEIGHT_SHARE: f32 = 0.35;
const CENTER_TALL_Y: i32 = 48;
/// QuakeSpasm's `SCR_DrawCenterString` area, its menu canvas: "`y = 200*0.35;
/// //johnfitz -- 320x200 coordinate system`" (REND-13.11).
const CENTER_MENU_AREA: [i32; 2] = [320, 200];
/// `%3i`'s columns.
const THREE_COLUMNS: usize = 3;

/// The colour of a number's pictures, `Sbar_DrawNum`'s `color` (HUD-1.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumberColor {
    /// `num_`.
    Normal,
    /// `anum_`, a low value.
    Red,
}

impl NumberColor {
    /// Red when `value` is at most `low` (HUD-1.2).
    const fn warning(value: i32, low: i32) -> Self {
        if value <= low {
            Self::Red
        } else {
            Self::Normal
        }
    }
}

/// How the centre print is shown: for its time, or typed out through an intermission
/// (HUD-3.2, HUD-3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CenterMode {
    /// Shown until its time is up.
    Timed,
    /// The intermission's: typed out at `scr_printspeed` and never taken down.
    Intermission,
}

/// The weapon pictures' names, `inv_<weapon>` (HUD-1.4).
pub const HUD_WEAPONS: [&str; 7] = [
    "shotgun", "sshotgun", "nailgun", "snailgun", "rlaunch", "srlaunch", "lightng",
];
/// The item pictures for bits 17 to 22 (HUD-1.4).
pub const HUD_ITEMS: [&str; 6] = [
    "sb_key1",
    "sb_key2",
    "sb_invis",
    "sb_invuln",
    "sb_suit",
    "sb_quad",
];

/// `IT_AXE`, the weapon the bar draws no picture for.
const IT_AXE: i32 = 4096;
/// Rogue's axe, `RIT_AXE` (WinQuake/quakedef.h), whose `IT_AXE` bit is its lava nailgun's.
const RIT_AXE: i32 = 2048;
/// The name a reading gives the axe.
const AXE: &str = "axe";

/// What the status bar shows of the player (HUD-1.2, HUD-1.4, AGPLAY-2.4): the numbers it draws
/// and the weapon, ammunition and items it marks, read as `Sbar_Draw` reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarReading {
    /// The health number, `STAT_HEALTH`.
    pub health: i32,
    /// The armour number: `STAT_ARMOR`, or 666 under the pentagram of protection.
    pub armor: i32,
    /// The ammunition number, `STAT_AMMO`, the active weapon's.
    pub ammo: i32,
    /// The active weapon, `STAT_ACTIVEWEAPON`, by the name of the picture the bar marks it
    /// with (`shotgun`, `rlaunch`, Hipnotic's `laser`, Rogue's `r_lava`), `axe` for the axe;
    /// `None` for a weapon the bar has no picture for.
    pub weapon: Option<&'static str>,
    /// The weapons the inventory row draws as held (HUD-1.4, HUD-4.2), by the same names, in its
    /// order; the axe has no picture there.
    pub weapons: Vec<&'static str>,
    /// The shells, nails, rockets and cells the inventory row counts.
    pub ammo_counts: [i32; AMMO_KINDS_USIZE],
    /// The items the bar draws, by their pictures' names: the keys, the powerups, the sigils
    /// and the mission packs' own.
    pub items: Vec<String>,
}

/// What the player's status bar shows of the player (AGPLAY-2.4), in the game's own bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerReading {
    /// Quake's and QuakeWorld's bar.
    Quake(BarReading),
    /// Hexen II's.
    Hexen2(Hexen2Reading),
}

/// [`AMMO_KINDS`] as a count of slots.
const AMMO_KINDS_USIZE: usize = 4;
/// The names a reading gives Hipnotic's weapons, by [`HIPNOTIC_WEAPON_BITS`]: the pictures'
/// of its own two and the proximity gun, and the grenade launcher's plain one.
const HIPNOTIC_WEAPON_NAMES: [&str; 4] = ["laser", "mjolnir", "rlaunch", "prox"];

/// One thing to draw on the screen, in the bar's 320 by 200 coordinates (HUD-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HudItem {
    /// A `gfx.wad` picture by name at a position, drawn with its transparent pixels cut.
    Pic {
        /// Its name in the WAD, such as `sbar` or `num_3`.
        name: String,
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
    },
    /// A background of the status bar, a `gfx.wad` picture by name at a position: id's
    /// `Sbar_DrawPic`, QuakeSpasm's `Sbar_DrawPicAlpha` at `scr_sbaralpha` (REND-13.10).
    BarBack {
        /// Its name in the WAD: `sbar`, `ibar`, `scorebar`, `r_invbar1` or `r_invbar2`.
        name: String,
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
    },
    /// A `gfx/*.lmp` picture by path.
    Lmp {
        /// Its path, such as `gfx/ranking.lmp`.
        path: String,
        /// Where its left edge is.
        x: LmpX,
        /// Its top edge.
        y: i32,
    },
    /// A picture of any format that a program under FTE shows, by the name that it says.
    Picture {
        /// The name.
        path: String,
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
    },
    /// A character of the console font at a position.
    Char {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The character.
        ch: u8,
    },
    /// Hexen II's `Draw_Character` of `ch + 256`, a character of the console font's second
    /// half, as `M_Print` writes and the small deathmatch overlay marks the viewer's frags
    /// (H2-23.1); Quake's `num &= 255` draws it as `ch`.
    HighChar {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The character, before the 256 is added.
        ch: u8,
    },
    /// Hexen II's `Draw_SmallCharacter`: a character of the `tinyfont` lump, which the status
    /// bar writes its numbers and words in (H2-23.1).
    SmallChar {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The character.
        ch: u8,
    },
    /// The console's background, `gfx/conback.lmp` across the screen with its top at
    /// `lines - height`, translucent when `lines` is at most three quarters of `height`
    /// (CON-3.2).
    ConsoleBack {
        /// The console's height in pixels.
        lines: i32,
        /// The screen's height.
        height: i32,
        /// `con_forcedup`: the console up with no game to show (CON-3.1).
        forced: ConsoleHold,
    },
    /// `Draw_FadeScreen`: what is laid over the view behind a menu (MENU-1.3, H2-27.13).
    Fade(Fade),
    /// Hexen II's `Draw_IntermissionPic`: a picture `Draw_CachePicNoTrans` loaded opaque,
    /// stretched over the whole screen (H2-24.5).
    Backdrop {
        /// Its path, such as `gfx/meso.lmp`.
        path: String,
    },
    /// `Draw_SubPic`: the part `src` of a `gfx.wad` picture, `srcx, srcy, width, height` in
    /// its pixels, drawn with its top-left corner at a position (QW-16.3).
    SubPic {
        /// Its name in the WAD.
        name: String,
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The part drawn: its left, top, width and height.
        src: [i32; 4],
    },
    /// `R_NetGraph`'s texture (QW-17.2): [`NET_GRAPH_SIZE`] palette indices, row by row from
    /// the top, 255 transparent, linearly filtered, drawn at its size.
    NetGraph {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The palette index of each texel.
        texels: Vec<u8>,
    },
    /// `Draw_TileClear`: the backtile over a rectangle (QW-16.1).
    TileClear {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// Its width.
        w: i32,
        /// Its height.
        h: i32,
    },
    /// A rectangle of a palette colour.
    Fill {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// Its width.
        w: i32,
        /// Its height.
        h: i32,
        /// Its palette colour.
        color: i32,
    },
    /// Hexen II's `Draw_BigCharacter`: cell `cell` of the menus' big font, 20 pixels square,
    /// eight to a row (H2-27.1).
    BigChar {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The cell, 0 to 26.
        cell: u8,
    },
    /// Hexen II's `ScrollTitle`: a picture lowered from above the top by `down` of its height,
    /// its top at `(int)(height * down) - height`, what is above the top not drawn
    /// (`Draw_TransPicCropped`, H2-27.2).
    Lowered {
        /// Its path, such as `gfx/menu/title0.lmp`.
        path: String,
        /// Where its left edge is.
        x: LmpX,
        /// How far it is down, 0 to 1.
        down: Fraction,
    },
}

/// A fraction a picture is lowered by (H2-27.2), kept as its bits so that an item compares
/// exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fraction(u32);

impl Fraction {
    /// The fraction `value`.
    #[must_use]
    pub const fn new(value: f32) -> Self {
        Self(value.to_bits())
    }

    /// Its value.
    #[must_use]
    pub const fn get(self) -> f32 {
        f32::from_bits(self.0)
    }
}

/// Where an `lmp` picture's left edge is, which may depend on its width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LmpX {
    /// At this x.
    At(i32),
    /// Centred on the canvas, `(vid.width - pic->width)/2`.
    Centred,
    /// Centred on this x, `160-pic->width/2` for 160 (QW-16.6).
    Around(i32),
}

/// Where a bar item is placed: on the bar at the bottom, centred on screens wider than 320
/// except in deathmatch (HUD-1), or on the whole screen (HUD-2, HUD-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Relative to the bar's bottom-left corner: `y` is from `HUD_SBAR_HEIGHT` above the
    /// screen's bottom, and `x` is offset by `(width - 320) / 2` unless deathmatch.
    Bar,
    /// Relative to the screen's top-left corner.
    Screen,
    /// Relative to the screen's top-left corner with `x` offset by `(width - 320) / 2`, as
    /// the deathmatch overlay is (HUD-2.2).
    Centered,
    /// The menu's 320 columns as `Centered` places them, from the screen's top: uHexen2's
    /// `M_DrawTransPic`, "`x + ((vid.width - 320)>>1), y`", centres only across (H2-27.12).
    Top,
}

/// What `Draw_FadeScreen` lays over the view behind a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fade {
    /// Quake's: the screen darkened with black (MENU-1.3, REND-13.10).
    Black,
    /// Hexen II's, uHexen2's GL build's: gold over the screen, and the specks of it drawn this
    /// frame (H2-27.13).
    Gold(Vec<Speck>),
}

/// An item with where it is anchored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// How its position is read.
    pub anchor: Anchor,
    /// What to draw.
    pub item: HudItem,
}

/// What the status bar reads of the client (HUD-1).
#[derive(Clone, Debug, PartialEq)]
pub struct HudInput<'a> {
    /// `cl.time`.
    pub time: f32,
    /// `cl.items`.
    pub items: i32,
    /// `cl.item_gettime`.
    pub item_gettime: &'a [f32; 32],
    /// `cl.stats`.
    pub stats: &'a [i32; 32],
    /// `cl.faceanimtime` (VIEW-4.1).
    pub faceanimtime: f32,
    /// `cl.maxclients`.
    pub maxclients: usize,
    /// `cl.gametype`.
    pub gametype: i32,
    /// The scoreboard.
    pub scores: &'a [Score],
    /// `cl.viewentity`.
    pub viewentity: usize,
    /// The level name.
    pub levelname: &'a [u8],
    /// `cl.intermission`.
    pub intermission: i32,
    /// `cl.completed_time`.
    pub completed_time: f32,
    /// `+showscores`.
    pub showscores: Scores,
    /// `sb_lines`: how many rows of the bar the view size leaves, 0, 24 or more.
    pub lines: i32,
    /// The game, whose mission packs draw their own items (HUD-4, HUD-5).
    pub game: MissionPacks,
    /// The server's `teamplay`, for Rogue's team colours (HUD-5.4).
    pub teamplay: f32,
}

/// `Sbar_itoa`: a number's decimal text, `-` first when negative.
fn itoa(num: i32) -> Vec<u8> {
    num.to_string().into_bytes()
}

impl Anchor {
    /// `Sbar_DrawNum`'s pictures (HUD-1.6): the last `digits` digits of `num`, right-aligned,
    /// red when `color` is [`NumberColor::Red`].
    fn number(
        self,
        out: &mut Vec<Placed>,
        x: i32,
        y: i32,
        num: i32,
        digits: usize,
        color: NumberColor,
    ) {
        let text = itoa(num);
        let shown = if text.len() > digits {
            text.get(text.len().saturating_sub(digits)..)
                .unwrap_or_default()
        } else {
            &text
        };
        let missing = i32::try_from(digits.saturating_sub(shown.len())).unwrap_or(0);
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
            out.push(Placed {
                anchor: self,
                item: HudItem::Pic { name, x, y },
            });
            x = x.saturating_add(HUD_NUM_WIDTH);
        }
    }

    /// A background of the bar by name at a position (REND-13.10).
    fn back(self, out: &mut Vec<Placed>, name: &str, x: i32, y: i32) {
        out.push(Placed {
            anchor: self,
            item: HudItem::BarBack {
                name: name.to_owned(),
                x,
                y,
            },
        });
    }

    /// A picture by name at a position.
    fn pic(self, out: &mut Vec<Placed>, name: &str, x: i32, y: i32) {
        out.push(Placed {
            anchor: self,
            item: HudItem::Pic {
                name: name.to_owned(),
                x,
                y,
            },
        });
    }
}

/// `Sbar_DrawCharacter`: a character of the bar, 4 to the right as id draws it (HUD-1.5).
fn bar_char(out: &mut Vec<Placed>, x: i32, y: i32, ch: u8) {
    out.push(Placed {
        anchor: Anchor::Bar,
        item: HudItem::Char {
            x: x.saturating_add(BAR_CHAR_NUDGE),
            y,
            ch,
        },
    });
}

/// `Sbar_DrawString`: a string of the bar from `x`.
fn bar_string(out: &mut Vec<Placed>, x: i32, y: i32, text: &[u8]) {
    for (i, &ch) in text.iter().enumerate() {
        let dx = i32::try_from(i).unwrap_or(0).saturating_mul(CHAR_SIZE);
        out.push(Placed {
            anchor: Anchor::Bar,
            item: HudItem::Char {
                x: x.saturating_add(dx),
                y,
                ch,
            },
        });
    }
}

/// `Sbar_SortFrags`: the client slots with a name, by frags descending, a stable bubble
/// sort (HUD-1.5).
#[must_use]
pub fn sort_frags(scores: &[Score]) -> Vec<usize> {
    let mut order: Vec<usize> = scores
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.name.is_empty())
        .map(|(i, _)| i)
        .collect();
    let n = order.len();
    for i in 0..n {
        for j in 0..n.saturating_sub(1).saturating_sub(i) {
            let (Some(&a), Some(&b)) = (order.get(j), order.get(j.saturating_add(1))) else {
                break;
            };
            let fa = scores.get(a).map_or(0, |s| s.frags);
            let fb = scores.get(b).map_or(0, |s| s.frags);
            if fa < fb {
                order.swap(j, j.saturating_add(1));
            }
        }
    }
    order
}

/// `Sbar_ColorForMap`: a colour row plus 8 (HUD-1.5).
#[must_use]
pub const fn color_for_map(m: i32) -> i32 {
    m.saturating_add(MAP_COLOR_OFFSET)
}

/// `%3i` of a number: three characters, right-aligned, spaces not drawn.
fn three(num: i32) -> [Option<u8>; THREE_COLUMNS] {
    let text = format!("{num:3}");
    let mut out = [None; THREE_COLUMNS];
    for (slot, c) in out.iter_mut().zip(
        text.bytes()
            .rev()
            .take(THREE_COLUMNS)
            .collect::<Vec<_>>()
            .into_iter()
            .rev(),
    ) {
        *slot = (c != b' ').then_some(c);
    }
    out
}

impl HudInput<'_> {
    /// What the bar shows of the player (AGPLAY-2.4), the numbers [`Self::status_bar`] draws.
    #[must_use]
    pub fn reading(&self) -> BarReading {
        let stats = self.stats;
        let rogue = self.game.has(MissionPack::Rogue);
        let hipnotic = self.game.has(MissionPack::Hipnotic);
        let active = stats[stat::ACTIVEWEAPON];
        let bit_of = |bit: u32| 1_i32.wrapping_shl(bit);
        let plain = (0..)
            .zip(HUD_WEAPONS)
            .find(|(bit, _)| active == IT_SHOTGUN.wrapping_shl(*bit))
            .map(|(_, name)| name);
        let pack = if rogue && active >= RIT_LAVA_NAILGUN {
            (0..)
                .zip(ROGUE_WEAPONS)
                .find(|(bit, _)| active == RIT_LAVA_NAILGUN.wrapping_shl(*bit))
                .map(|(_, name)| name)
        } else if hipnotic {
            HIPNOTIC_WEAPON_BITS
                .iter()
                .zip(HIPNOTIC_WEAPON_NAMES)
                .find(|(bit, _)| active == bit_of(**bit))
                .map(|(_, name)| name)
        } else {
            None
        };
        let axe = if rogue { RIT_AXE } else { IT_AXE };
        let weapon = pack.or(plain).or_else(|| (active == axe).then_some(AXE));
        let held = |bit: u32| self.items & bit_of(bit) != 0;
        let mut weapons: Vec<&'static str> = (0..)
            .zip(HUD_WEAPONS)
            .filter(|(bit, _)| held(*bit))
            .map(|(_, name)| name)
            .collect();
        if hipnotic {
            for (bit, name) in HIPNOTIC_WEAPON_BITS.into_iter().zip(HIPNOTIC_WEAPON_NAMES) {
                // HUD-4.3: the grenade launcher is in both rows.
                if held(bit) && !weapons.contains(&name) {
                    weapons.push(name);
                }
            }
        }
        if rogue && active >= RIT_LAVA_NAILGUN {
            // HUD-5.1: the row draws a powered-up weapon only while it is the active one.
            weapons.extend(pack);
        }
        let mut items = Vec::new();
        for (bit, name) in (ITEM_FIRST_BIT..).zip(HUD_ITEMS) {
            if self.items & bit_of(bit) != 0 {
                items.push(name.to_owned());
            }
        }
        let packs: &[(u32, &[&str; 2])] = match (hipnotic, rogue) {
            (true, true) => &[
                (HIPNOTIC_ITEM_FIRST_BIT, &HIPNOTIC_ITEMS),
                (ROGUE_ITEM_FIRST_BIT, &ROGUE_ITEMS),
            ],
            (true, false) => &[(HIPNOTIC_ITEM_FIRST_BIT, &HIPNOTIC_ITEMS)],
            (false, true) => &[(ROGUE_ITEM_FIRST_BIT, &ROGUE_ITEMS)],
            (false, false) => &[],
        };
        for (first, names) in packs {
            for (bit, name) in (*first..).zip(*names) {
                if self.items & bit_of(bit) != 0 {
                    items.push((*name).to_owned());
                }
            }
        }
        if !rogue {
            for i in 0..SIGILS {
                if self.items & bit_of(SIGIL_FIRST_BIT.saturating_add(i)) != 0 {
                    items.push(format!("sb_sigil{}", i.saturating_add(1)));
                }
            }
        }
        BarReading {
            health: stats[stat::HEALTH],
            armor: self.armor_number(),
            ammo: stats[stat::AMMO],
            weapon,
            weapons,
            ammo_counts: [
                stats[stat::SHELLS],
                stats[stat::NAILS],
                stats[stat::ROCKETS],
                stats[stat::CELLS],
            ],
            items,
        }
    }

    /// The armour number the bar draws: `STAT_ARMOR`, or 666 under the pentagram (HUD-1.4).
    const fn armor_number(&self) -> i32 {
        if self.items & IT_INVULNERABILITY != 0 {
            INVULNERABLE_ARMOR
        } else {
            self.stats[stat::ARMOR]
        }
    }

    /// `Sbar_Draw` (HUD-1.1 to HUD-1.6) and the scoreboards it draws (HUD-2.1, HUD-2.2): the
    /// status bar's items, in drawing order; `screen_height` places the frag list's blocks.
    #[must_use]
    pub fn status_bar(&self, screen_height: i32) -> Vec<Placed> {
        let mut out = Vec::new();
        let stats = self.stats;
        if self.lines > HUD_SBAR_HEIGHT {
            self.inventory(&mut out);
            if self.maxclients != 1 {
                self.frags(&mut out, screen_height);
            }
        }
        if self.showscores == Scores::Shown || stats[stat::HEALTH] <= 0 {
            Anchor::Bar.back(&mut out, "scorebar", 0, 0);
            self.scoreboard(&mut out);
        } else if self.lines != 0 {
            Anchor::Bar.back(&mut out, "sbar", 0, 0);
            // HUD-4.1: Hipnotic's keys, on the bar.
            if self.game.has(MissionPack::Hipnotic) {
                if self.items & IT_KEY1 != 0 {
                    Anchor::Bar.pic(&mut out, "sb_key1", HIPNOTIC_KEYS_X, HIPNOTIC_KEY1_Y);
                }
                if self.items & IT_KEY2 != 0 {
                    Anchor::Bar.pic(&mut out, "sb_key2", HIPNOTIC_KEYS_X, HIPNOTIC_KEY2_Y);
                }
            }
            // HUD-1.2: armour.
            if self.items & IT_INVULNERABILITY != 0 {
                Anchor::Bar.number(
                    &mut out,
                    ARMOR_X,
                    0,
                    self.armor_number(),
                    NUMBER_DIGITS,
                    NumberColor::Red,
                );
                Anchor::Bar.pic(&mut out, "disc", 0, 0);
            } else {
                let armor = self.armor_number();
                Anchor::Bar.number(
                    &mut out,
                    ARMOR_X,
                    0,
                    armor,
                    NUMBER_DIGITS,
                    NumberColor::warning(armor, HUD_LOW_ARMOR),
                );
                // HUD-5.3: Rogue's armour bits.
                let armors = if self.game.has(MissionPack::Rogue) {
                    [RIT_ARMOR3, RIT_ARMOR2, RIT_ARMOR1]
                } else {
                    [IT_ARMOR3, IT_ARMOR2, IT_ARMOR1]
                };
                let armor_pic = armors
                    .into_iter()
                    .zip(["sb_armor3", "sb_armor2", "sb_armor1"])
                    .find(|(bit, _)| self.items & bit != 0);
                if let Some((_, name)) = armor_pic {
                    Anchor::Bar.pic(&mut out, name, 0, 0);
                }
            }
            self.face(&mut out);
            let health = stats[stat::HEALTH];
            Anchor::Bar.number(
                &mut out,
                HEALTH_X,
                0,
                health,
                NUMBER_DIGITS,
                NumberColor::warning(health, HUD_LOW_HEALTH),
            );
            // HUD-5.3: Rogue's ammo bits and its three ammo pictures, the plasma's and the
            // multi-rockets' as id pairs them.
            let ammo_pics: &[(i32, &str)] = if self.game.has(MissionPack::Rogue) {
                &[
                    (RIT_SHELLS, "sb_shells"),
                    (RIT_NAILS, "sb_nails"),
                    (RIT_ROCKETS, "sb_rocket"),
                    (RIT_CELLS, "sb_cells"),
                    (RIT_LAVA_NAILS, "r_ammolava"),
                    (RIT_PLASMA_AMMO, "r_ammomulti"),
                    (RIT_MULTI_ROCKETS, "r_ammoplasma"),
                ]
            } else {
                &[
                    (IT_SHELLS, "sb_shells"),
                    (IT_NAILS, "sb_nails"),
                    (IT_ROCKETS, "sb_rocket"),
                    (IT_CELLS, "sb_cells"),
                ]
            };
            let ammo_pic = ammo_pics.iter().find(|(bit, _)| self.items & bit != 0);
            if let Some((_, name)) = ammo_pic {
                Anchor::Bar.pic(&mut out, name, AMMO_PIC_X, 0);
            }
            let ammo = stats[stat::AMMO];
            Anchor::Bar.number(
                &mut out,
                AMMO_X,
                0,
                ammo,
                NUMBER_DIGITS,
                NumberColor::warning(ammo, HUD_LOW_AMMO),
            );
        }
        out
    }

    /// `Sbar_IntermissionOverlay` and `Sbar_FinaleOverlay` (HUD-2.3): the overlay for the
    /// intermission kind, 1 for the intermission and 2 or 3 for the finale and cutscene.
    #[must_use]
    pub fn intermission_overlay(&self) -> Vec<Placed> {
        let mut out = Vec::new();
        if self.intermission != 1 {
            out.push(Placed {
                anchor: Anchor::Screen,
                item: HudItem::Lmp {
                    path: "gfx/finale.lmp".to_owned(),
                    x: LmpX::Centred,
                    y: FINALE_Y,
                },
            });
            return out;
        }
        if self.gametype == HUD_GAME_DEATHMATCH {
            self.deathmatch_overlay(&mut out);
            return out;
        }
        out.push(Placed {
            anchor: Anchor::Screen,
            item: HudItem::Lmp {
                path: "gfx/complete.lmp".to_owned(),
                x: LmpX::At(COMPLETE_X),
                y: COMPLETE_Y,
            },
        });
        out.push(Placed {
            anchor: Anchor::Screen,
            item: HudItem::Lmp {
                path: "gfx/inter.lmp".to_owned(),
                x: LmpX::At(0),
                y: INTER_Y,
            },
        });
        let dig = float_to_int(self.completed_time / MINUTE);
        let screen_number = |out: &mut Vec<Placed>, x: i32, y: i32, num: i32| {
            Anchor::Screen.number(out, x, y, num, NUMBER_DIGITS, NumberColor::Normal);
        };
        screen_number(&mut out, INTER_NUMBER_X, INTER_TIME_Y, dig);
        let minute = float_to_int(MINUTE);
        let num = float_to_int(self.completed_time - int_to_float(dig.saturating_mul(minute)));
        Anchor::Screen.pic(&mut out, "num_colon", INTER_COLON_X, INTER_TIME_Y);
        Anchor::Screen.pic(
            &mut out,
            &format!("num_{}", num.checked_div(DECIMAL).unwrap_or(0)),
            INTER_TENS_X,
            INTER_TIME_Y,
        );
        Anchor::Screen.pic(
            &mut out,
            &format!("num_{}", num.checked_rem(DECIMAL).unwrap_or(0)),
            INTER_UNITS_X,
            INTER_TIME_Y,
        );
        let stats = self.stats;
        for (y, done, total) in [
            (INTER_SECRETS_Y, stat::SECRETS, stat::TOTALSECRETS),
            (INTER_MONSTERS_Y, stat::MONSTERS, stat::TOTALMONSTERS),
        ] {
            screen_number(
                &mut out,
                INTER_NUMBER_X,
                y,
                stats.get(done).copied().unwrap_or(0),
            );
            Anchor::Screen.pic(&mut out, "num_slash", INTER_SLASH_X, y);
            screen_number(
                &mut out,
                INTER_TOTAL_X,
                y,
                stats.get(total).copied().unwrap_or(0),
            );
        }
        out
    }

    /// `Sbar_DrawInventory`'s flash of the weapon at item bit `bit` (HUD-1.4).
    fn flashon(&self, bit: u32) -> Flash {
        let gettime = self
            .item_gettime
            .get(usize::try_from(bit).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(0.0);
        let flashon = float_to_int((self.time - gettime) * FLASH_RATE);
        if flashon >= HUD_FLASH_FRAMES {
            if self.stats[stat::ACTIVEWEAPON] == 1_i32.wrapping_shl(bit) {
                Flash::Active
            } else {
                Flash::Owned
            }
        } else {
            // `(flashon%5) + 2`, C's remainder, so a time behind the pickup can give 0 or 1.
            Flash::from_index(
                flashon
                    .checked_rem(FLASH_CYCLE)
                    .unwrap_or(0)
                    .saturating_add(2),
            )
        }
    }

    /// `Sbar_DrawInventory` (HUD-1.4, HUD-4.2 to HUD-4.4, HUD-5.1, HUD-5.2).
    fn inventory(&self, out: &mut Vec<Placed>) {
        let rogue = self.game.has(MissionPack::Rogue);
        let hipnotic = self.game.has(MissionPack::Hipnotic);
        let active = self.stats[stat::ACTIVEWEAPON];
        // HUD-5.1: Rogue's bar, by whether a powered-up weapon is active.
        let bar = match (rogue, active >= RIT_LAVA_NAILGUN) {
            (false, _) => "ibar",
            (true, true) => "r_invbar1",
            (true, false) => "r_invbar2",
        };
        Anchor::Bar.back(out, bar, 0, INVENTORY_Y);
        for (i, weapon) in HUD_WEAPONS.iter().enumerate() {
            let bit = u32::try_from(i).unwrap_or(u32::MAX);
            if self.items & IT_SHOTGUN.wrapping_shl(bit) == 0 {
                continue;
            }
            row_pic(
                out,
                &self.flashon(bit).picture(weapon),
                0,
                i,
                WEAPON_SPACING,
            );
        }
        if hipnotic {
            self.hipnotic_weapons(out);
        }
        // HUD-5.1: Rogue's powered-up weapon over its plain one.
        if rogue && active >= RIT_LAVA_NAILGUN {
            for (i, weapon) in ROGUE_WEAPONS.iter().enumerate() {
                let bit = u32::try_from(i).unwrap_or(u32::MAX);
                if active == RIT_LAVA_NAILGUN.wrapping_shl(bit) {
                    let x = ROGUE_WEAPON_FIRST_SLOT.saturating_mul(WEAPON_SPACING);
                    row_pic(out, weapon, x, i, WEAPON_SPACING);
                }
            }
        }
        for i in 0..AMMO_KINDS {
            let value = self
                .stats
                .get(stat::SHELLS.saturating_add(usize::try_from(i).unwrap_or(0)))
                .copied()
                .unwrap_or(0);
            for (d, c) in three(value).into_iter().enumerate() {
                let Some(c) = c else { continue };
                let x = (AMMO_COLUMNS
                    .saturating_mul(i)
                    .saturating_add(i32::try_from(d).unwrap_or(0))
                    .saturating_add(1))
                .saturating_mul(CHAR_SIZE)
                .saturating_sub(2);
                bar_char(out, x, INVENTORY_Y, small_digit(c));
            }
        }
        for (i, item) in HUD_ITEMS.iter().enumerate() {
            let bit =
                1_i32.wrapping_shl(ITEM_FIRST_BIT.saturating_add(u32::try_from(i).unwrap_or(0)));
            // HUD-4.1: Hipnotic draws its keys on the bar instead.
            if self.items & bit != 0 && (!hipnotic || i >= 2) {
                row_pic(out, item, ITEMS_X, i, ITEM_SPACING);
            }
        }
        // HUD-4.4, HUD-5.2: the packs' own items, Rogue's in place of the sigils.
        if hipnotic {
            self.pack_items(out, HIPNOTIC_ITEM_FIRST_BIT, &HIPNOTIC_ITEMS);
        }
        if rogue {
            self.pack_items(out, ROGUE_ITEM_FIRST_BIT, &ROGUE_ITEMS);
        } else {
            for i in 0..SIGILS {
                let bit = 1_i32.wrapping_shl(SIGIL_FIRST_BIT.saturating_add(i));
                if self.items & bit != 0 {
                    let name = format!("sb_sigil{}", i.saturating_add(1));
                    row_pic(
                        out,
                        &name,
                        SIGILS_X,
                        usize::try_from(i).unwrap_or(0),
                        CHAR_SIZE,
                    );
                }
            }
        }
    }

    /// A mission pack's two items from item bit `first`, each drawn while it is held (HUD-4.4,
    /// HUD-5.2).
    fn pack_items(&self, out: &mut Vec<Placed>, first: u32, names: &[&str; 2]) {
        for (i, name) in names.iter().enumerate() {
            let bit = 1_i32.wrapping_shl(first.saturating_add(u32::try_from(i).unwrap_or(0)));
            if self.items & bit != 0 {
                row_pic(out, name, PACK_ITEMS_X, i, ITEM_SPACING);
            }
        }
    }

    /// `Sbar_DrawInventory`'s Hipnotic weapons (HUD-4.2, HUD-4.3): the laser cannon and Mjolnir
    /// after the seven, and the proximity gun sharing the grenade launcher's slot.
    fn hipnotic_weapons(&self, out: &mut Vec<Placed>) {
        let column = |flash: Flash, j: usize| {
            flash.picture(HIPNOTIC_WEAPONS.get(j).copied().unwrap_or_default())
        };
        // `grenadeflashing`: the grenade launcher drawn flashing with the proximity gun's picture.
        let mut grenade_flashing = false;
        for (i, &bit) in HIPNOTIC_WEAPON_BITS.iter().enumerate() {
            if self.items & 1_i32.wrapping_shl(bit) == 0 {
                continue;
            }
            let flash = self.flashon(bit);
            match i {
                HIPNOTIC_GRENADE => {
                    if self.items & HIT_PROXIMITY_GUN != 0 && flash != Flash::Owned {
                        grenade_flashing = true;
                        let name = column(flash, HIPNOTIC_GRENADE);
                        Anchor::Bar.pic(out, &name, GRENADE_SLOT_X, INVENTORY_ICONS_Y);
                    }
                }
                HIPNOTIC_PROXIMITY => {
                    let name = if self.items & IT_GRENADE_LAUNCHER == 0 {
                        Some(column(flash, HIPNOTIC_PROXIMITY_ALONE))
                    } else if grenade_flashing {
                        None
                    } else if flash != Flash::Owned {
                        Some(column(flash, HIPNOTIC_PROXIMITY))
                    } else {
                        Some(column(Flash::Owned, HIPNOTIC_PROXIMITY))
                    };
                    if let Some(name) = name {
                        Anchor::Bar.pic(out, &name, GRENADE_SLOT_X, INVENTORY_ICONS_Y);
                    }
                }
                _ => row_pic(
                    out,
                    &column(flash, i),
                    HIPNOTIC_WEAPONS_X,
                    i,
                    WEAPON_SPACING,
                ),
            }
        }
    }

    /// `Sbar_DrawFrags` (HUD-1.5).
    fn frags(&self, out: &mut Vec<Placed>, screen_height: i32) {
        let order = sort_frags(self.scores);
        let mut x = FRAGS_COLUMN;
        let y = screen_height
            .saturating_sub(HUD_SBAR_HEIGHT)
            .saturating_sub(FRAGS_ABOVE);
        for &k in order.iter().take(FRAG_BLOCKS) {
            let Some(s) = self.scores.get(k) else {
                continue;
            };
            let (top, bottom) = s.map_colors();
            let block_x = x.saturating_mul(CHAR_SIZE).saturating_add(FRAG_BLOCK_X);
            out.push(Placed {
                anchor: Anchor::Bar,
                item: HudItem::Fill {
                    x: block_x,
                    y: y.saturating_sub(screen_height.saturating_sub(HUD_SBAR_HEIGHT)),
                    w: FRAG_BLOCK_WIDTH,
                    h: FRAG_TOP_HEIGHT,
                    color: top,
                },
            });
            out.push(Placed {
                anchor: Anchor::Bar,
                item: HudItem::Fill {
                    x: block_x,
                    y: y.saturating_add(FRAG_TOP_HEIGHT)
                        .saturating_sub(screen_height.saturating_sub(HUD_SBAR_HEIGHT)),
                    w: FRAG_BLOCK_WIDTH,
                    h: FRAG_BOTTOM_HEIGHT,
                    color: bottom,
                },
            });
            let text = format!("{:3}", s.frags);
            for (j, ch) in text.bytes().enumerate() {
                let column = x
                    .saturating_add(1)
                    .saturating_add(i32::try_from(j).unwrap_or(0));
                bar_char(out, column.saturating_mul(CHAR_SIZE), INVENTORY_Y, ch);
            }
            if k == self.viewentity.wrapping_sub(1) {
                let left = x.saturating_mul(CHAR_SIZE).saturating_add(2);
                bar_char(out, left, INVENTORY_Y, FRAG_MARK_LEFT);
                let right = x
                    .saturating_add(FRAG_BLOCK_COLUMNS)
                    .saturating_mul(CHAR_SIZE)
                    .saturating_sub(FRAG_MARK_INSET);
                bar_char(out, right, INVENTORY_Y, FRAG_MARK_RIGHT);
            }
            x = x.saturating_add(FRAG_BLOCK_COLUMNS);
        }
    }

    /// Rogue's team colours in the face's place (HUD-5.4): the border, the viewer's shirt and
    /// trousers and their frags, or nothing when the game is not in one of Rogue's team modes.
    fn rogue_team_face(&self, out: &mut Vec<Placed>) -> TeamFace {
        if !self.game.has(MissionPack::Rogue)
            || self.maxclients == 1
            || self.teamplay <= ROGUE_TEAMS_ABOVE
            || self.teamplay >= ROGUE_TEAMS_BELOW
        {
            return TeamFace::Face;
        }
        let score = self
            .scores
            .get(self.viewentity.wrapping_sub(1))
            .cloned()
            .unwrap_or_default();
        let (top, bottom) = score.map_colors();
        Anchor::Bar.pic(out, "r_teambord", FACE_X, 0);
        for (y, color) in [(TEAM_TOP_Y, top), (TEAM_BOTTOM_Y, bottom)] {
            out.push(Placed {
                anchor: Anchor::Bar,
                item: HudItem::Fill {
                    x: TEAM_FILL_X,
                    y,
                    w: TEAM_FILL_WIDTH,
                    h: TEAM_FILL_HEIGHT,
                    color,
                },
            });
        }
        let text = format!("{:3}", score.frags);
        for (&x, c) in TEAM_FRAGS_X.iter().zip(text.bytes()) {
            if top != TEAM_PLAIN_TOP {
                bar_char(out, x, TEAM_TOP_Y, c);
            } else if c != b' ' {
                bar_char(out, x, TEAM_TOP_Y, small_digit(c));
            }
        }
        TeamFace::Team
    }

    /// `Sbar_DrawFace` (HUD-1.3, HUD-5.4).
    fn face(&self, out: &mut Vec<Placed>) {
        if self.rogue_team_face(out) == TeamFace::Team {
            return;
        }
        let both = IT_INVISIBILITY | IT_INVULNERABILITY;
        let name = if self.items & both == both {
            "face_inv2".to_owned()
        } else if self.items & IT_QUAD != 0 {
            "face_quad".to_owned()
        } else if self.items & IT_INVISIBILITY != 0 {
            "face_invis".to_owned()
        } else if self.items & IT_INVULNERABILITY != 0 {
            "face_invul2".to_owned()
        } else {
            let health = self.stats[stat::HEALTH];
            let most = FACES.saturating_sub(1);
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
        Anchor::Bar.pic(out, &name, FACE_X, 0);
    }

    /// `Sbar_DrawScoreboard` (HUD-2.1): the solo scoreboard, then the deathmatch overlay in
    /// deathmatch.
    fn scoreboard(&self, out: &mut Vec<Placed>) {
        let stats = self.stats;
        let text = format!(
            "Monsters:{:3} /{:3}",
            stats[stat::MONSTERS],
            stats[stat::TOTALMONSTERS]
        );
        bar_string(out, SCORE_X, SCORE_ROW1_Y, text.as_bytes());
        let text = format!(
            "Secrets :{:3} /{:3}",
            stats[stat::SECRETS],
            stats[stat::TOTALSECRETS]
        );
        bar_string(out, SCORE_X, SCORE_ROW2_Y, text.as_bytes());
        let minutes = float_to_int(self.time / MINUTE);
        let seconds = float_to_int(self.time - MINUTE * int_to_float(minutes));
        let tens = seconds.checked_div(DECIMAL).unwrap_or(0);
        let units = seconds.saturating_sub(DECIMAL.saturating_mul(tens));
        let text = format!("Time :{minutes:3}:{tens}{units}");
        bar_string(out, SCORE_TIME_X, SCORE_ROW1_Y, text.as_bytes());
        let l = i32::try_from(self.levelname.len()).unwrap_or(0);
        let half = CHAR_SIZE >> 1;
        bar_string(
            out,
            SCORE_LEVEL_CENTRE.saturating_sub(l.saturating_mul(half)),
            SCORE_ROW2_Y,
            self.levelname,
        );
        if self.gametype == HUD_GAME_DEATHMATCH {
            self.deathmatch_overlay(out);
        }
    }

    /// `Sbar_DeathmatchOverlay` (HUD-2.2).
    fn deathmatch_overlay(&self, out: &mut Vec<Placed>) {
        out.push(Placed {
            anchor: Anchor::Screen,
            item: HudItem::Lmp {
                path: "gfx/ranking.lmp".to_owned(),
                x: LmpX::Centred,
                y: RANKING_Y,
            },
        });
        let order = sort_frags(self.scores);
        let x = RANKING_X;
        let mut y = RANKING_TOP;
        for &k in &order {
            let Some(s) = self.scores.get(k) else {
                continue;
            };
            let (top, bottom) = s.map_colors();
            out.push(Placed {
                anchor: Anchor::Centered,
                item: HudItem::Fill {
                    x,
                    y,
                    w: RANKING_BLOCK_WIDTH,
                    h: RANKING_BLOCK_HEIGHT,
                    color: top,
                },
            });
            out.push(Placed {
                anchor: Anchor::Centered,
                item: HudItem::Fill {
                    x,
                    y: y.saturating_add(RANKING_BLOCK_HEIGHT),
                    w: RANKING_BLOCK_WIDTH,
                    h: RANKING_BLOCK_HEIGHT,
                    color: bottom,
                },
            });
            let text = format!("{:3}", s.frags);
            for (j, ch) in text.bytes().enumerate() {
                out.push(Placed {
                    anchor: Anchor::Centered,
                    item: HudItem::Char {
                        x: (x.saturating_add(CHAR_SIZE)).saturating_add(
                            i32::try_from(j).unwrap_or(0).saturating_mul(CHAR_SIZE),
                        ),
                        y,
                        ch,
                    },
                });
            }
            if k == self.viewentity.wrapping_sub(1) {
                out.push(Placed {
                    anchor: Anchor::Centered,
                    item: HudItem::Char {
                        x: x.saturating_sub(CHAR_SIZE),
                        y,
                        ch: RANKING_MARK,
                    },
                });
            }
            for (j, &ch) in s.name.iter().enumerate() {
                out.push(Placed {
                    anchor: Anchor::Centered,
                    item: HudItem::Char {
                        x: (x.saturating_add(RANKING_NAME_X)).saturating_add(
                            i32::try_from(j).unwrap_or(0).saturating_mul(CHAR_SIZE),
                        ),
                        y,
                        ch,
                    },
                });
            }
            y = y.saturating_add(RANKING_ROW);
        }
    }
}

/// `flashon` of `Sbar_DrawInventory` (HUD-1.4): which of a weapon's pictures is drawn,
/// `sb_weapons[flashon]` and `hsb_weapons[flashon]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flash {
    /// 0: `inv_`, owned.
    Owned,
    /// 1: `inv2_`, the active weapon.
    Active,
    /// 2 to 6: `inva1_` to `inva5_`, the frame `k` of 1 to 5 after it was picked up; `k` is
    /// the index less one whatever it is, as id indexes the array with it.
    Picked(i32),
}

impl Flash {
    /// The picture `sb_weapons[flashon]` indexes: 0 and 1 the plain and the active one, any
    /// other `k` the frame `inva<k - 1>_`.
    const fn from_index(flashon: i32) -> Self {
        match flashon {
            0 => Self::Owned,
            1 => Self::Active,
            k => Self::Picked(k.saturating_sub(1)),
        }
    }

    /// The weapon's picture in this frame.
    fn picture(self, weapon: &str) -> String {
        match self {
            Self::Owned => format!("inv_{weapon}"),
            Self::Active => format!("inv2_{weapon}"),
            Self::Picked(k) => format!("inva{k}_{weapon}"),
        }
    }
}

/// `18 + num[d] - '0'`: a character of `%3i` in the small yellow digits (HUD-1.4), C's int
/// sum, so a `-` is character 15.
const fn small_digit(c: u8) -> u8 {
    SMALL_DIGITS.wrapping_add(c).wrapping_sub(b'0')
}

/// A picture of the inventory row at slot `i` of `spacing` pixels from `x`.
fn row_pic(out: &mut Vec<Placed>, name: &str, x: i32, i: usize, spacing: i32) {
    let x = x.saturating_add(i32::try_from(i).unwrap_or(0).saturating_mul(spacing));
    Anchor::Bar.pic(out, name, x, INVENTORY_ICONS_Y);
}

/// What `Sbar_DrawFace` drew in the face's place (HUD-5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TeamFace {
    /// Rogue's team colours, and no face.
    Team,
    /// Nothing yet: the face follows.
    Face,
}

impl Score {
    /// `Sbar_ColorForMap` of the shirt's and the trousers' colour rows (HUD-1.5).
    const fn map_colors(&self) -> (i32, i32) {
        (
            color_for_map(self.colors & TOP_COLOR_MASK),
            color_for_map((self.colors & BOTTOM_COLOR_MASK) << COLOR_ROW_SHIFT),
        )
    }
}

/// Whether a centre print is word-wrapped when it is kept: the rerelease's `scr_usekfont`
/// (RRE-5.1, RRE-5.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterWrap {
    /// `scr_usekfont 0`, its default: the text is kept as it came.
    #[default]
    Off,
    /// `scr_usekfont` set: lines longer than [`RRE_CENTER_WRAP_COLUMNS`] are wrapped.
    Kfont,
}

impl CenterWrap {
    /// The wrap for a value of `scr_usekfont`, as "`scr_usekfont.value ? 40 : 0`" reads it
    /// (RRE-5.2).
    #[must_use]
    pub fn from_setting(value: f32) -> Self {
        // C's truth of the value: any value but zero, a NaN among them.
        if value == 0.0 { Self::Off } else { Self::Kfont }
    }

    /// `COM_WordWrap`'s `maxcols`: none for its 0 (RRE-5.2).
    const fn columns(self) -> Option<usize> {
        match self {
            Self::Off => None,
            Self::Kfont => Some(RRE_CENTER_WRAP_COLUMNS),
        }
    }
}

/// The centre print (HUD-3).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CenterPrint {
    text: Vec<u8>,
    /// How the next text is kept (RRE-5.2).
    wrap: CenterWrap,
    /// `scr_centertime_off`.
    time_off: f32,
    /// `scr_centertime_start`.
    start: f32,
    lines: usize,
}

/// Which engine's 2D layout the host draws the client's screen in (REND-13.10): GLQuake's one
/// layer, or QuakeSpasm's canvases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// GLQuake's: everything on one layer the screen's size.
    #[default]
    GlQuake,
    /// QuakeSpasm's `GL_SetCanvas` canvases.
    QuakeSpasm,
}

impl CenterPrint {
    /// Changes how the next text is kept, as `scr_usekfont` says when it is printed
    /// (RRE-5.2); the text already kept stays as it is.
    pub const fn set_wrap(&mut self, wrap: CenterWrap) {
        self.wrap = wrap;
    }

    /// `SCR_CenterPrint (str)` (HUD-3.1), keeping `str` through QuakeSpasm's `COM_WordWrap`
    /// (RRE-5.2): at most 1023 bytes, wrapped while `scr_usekfont` is set.
    /// It shows for `centertime` seconds, `scr_centertime` (VIEW-7.1).
    pub fn set(&mut self, text: &[u8], time: f32, centertime: f32) {
        self.text = com_word_wrap(text, RRE_CENTER_SIZE, self.wrap.columns());
        self.time_off = centertime;
        self.start = time;
        self.lines = self
            .text
            .iter()
            .map(|&b| usize::from(b == b'\n'))
            .sum::<usize>()
            .saturating_add(1);
    }

    /// `SCR_BeginLoadingPlaque`'s "`scr_centertime_off = 0;`": the text's time is up
    /// (VIEW-7.7).
    pub const fn time_up(&mut self) {
        self.time_off = 0.0;
    }

    /// The lines the text has.
    #[must_use]
    pub const fn lines(&self) -> usize {
        self.lines
    }

    /// The text, while its time is not up: Hexen II's `SCR_CheckDrawCenterString`, "`if
    /// (scr_centertime_off <= 0 && !cl.intermission) return;`", whose intermission draws no
    /// centre print (H2-24.2).
    #[must_use]
    pub fn showing(&self) -> Option<&[u8]> {
        (self.time_off > 0.0).then_some(self.text.as_slice())
    }

    /// `SCR_CheckDrawCenterString`'s `scr_centertime_off -= host_frametime` (HUD-3.2): a
    /// frame's time taken off the time the text is shown.
    pub fn advance(&mut self, frametime: f32) {
        self.time_off -= frametime;
    }

    /// [`CenterPrint::draw`] placed in `layout` (REND-13.11): GLQuake's on the screen;
    /// QuakeSpasm's "`GL_SetCanvas (CANVAS_MENU);`", laid out on its 320 by 200 and raised a
    /// line when the `crosshair` setting is set, "`if (crosshair.value) y -= 8;`".
    #[must_use]
    pub fn place(
        &self,
        (time, mode): (f32, CenterMode),
        layout: Layout,
        screen: [i32; 2],
        printspeed: f32,
        crosshair: f32,
    ) -> Vec<Placed> {
        let (anchor, area, raise) = match layout {
            Layout::GlQuake => (Anchor::Screen, screen, 0),
            Layout::QuakeSpasm if crosshair != 0.0 => {
                (Anchor::Centered, CENTER_MENU_AREA, CHAR_SIZE)
            }
            Layout::QuakeSpasm => (Anchor::Centered, CENTER_MENU_AREA, 0),
        };
        self.draw(time, mode, area, printspeed)
            .into_iter()
            .map(|item| Placed {
                anchor,
                item: match item {
                    HudItem::Char { x, y, ch } => HudItem::Char {
                        x,
                        y: y.saturating_sub(raise),
                        ch,
                    },
                    other => other,
                },
            })
            .collect()
    }

    /// The rest of `SCR_CheckDrawCenterString`, then `SCR_DrawCenterString` (HUD-3.2,
    /// HUD-3.3): the characters to draw at `time` on a screen `width` by `height` in `mode`,
    /// none once the time is up outside an intermission. The screen is the one drawn on, not
    /// the one the text was printed on (HUD-6.2). The finale types `printspeed` characters a
    /// second, `scr_printspeed` (VIEW-7.1).
    #[must_use]
    pub fn draw(
        &self,
        time: f32,
        mode: CenterMode,
        [width, height]: [i32; 2],
        printspeed: f32,
    ) -> Vec<HudItem> {
        if self.time_off <= 0.0 && mode == CenterMode::Timed {
            return Vec::new();
        }
        let mut remaining = match mode {
            CenterMode::Intermission => float_to_int(printspeed * (time - self.start)),
            CenterMode::Timed => CENTER_UNLIMITED,
        };
        let mut out = Vec::new();
        let mut y = if self.lines <= CENTER_SHORT_LINES {
            float_to_int(int_to_float(height) * CENTER_HEIGHT_SHARE)
        } else {
            CENTER_TALL_Y
        };
        for line in self.text.split(|&b| b == b'\n') {
            let shown = line
                .get(..line.len().min(HUD_CENTER_LINE_LENGTH))
                .unwrap_or_default();
            let l = i32::try_from(shown.len()).unwrap_or(0);
            let mut x = width
                .saturating_sub(l.saturating_mul(CHAR_SIZE))
                .checked_div(2)
                .unwrap_or(0);
            for &ch in shown {
                out.push(HudItem::Char { x, y, ch });
                // `if (!remaining--) return`: the character is drawn, then the count checked.
                let was = remaining;
                remaining = remaining.saturating_sub(1);
                if was == 0 {
                    return out;
                }
                x = x.saturating_add(CHAR_SIZE);
            }
            y = y.saturating_add(CHAR_SIZE);
        }
        out
    }
}

mod hexen2;
mod quakeworld;

pub use self::hexen2::{
    Armor, BAR_BUMP_HEIGHT, BAR_TOP_HEIGHT, BAR_TOTAL_HEIGHT, BarOutcome, BarState, BarValues,
    Hexen2Bar, Hexen2Reading, Hexen2Screen, INVENTORY_SLOTS, InfoStrings, Inventory, Lasted,
    Printed, PuzzleNames, Showing, Story, TextBreaks,
};
pub use self::quakeworld::{
    Autocam, BarPlayer, Board, HudSwap, PingRequest, QuakeWorldBar, Rows, Sbar,
};

#[cfg(test)]
mod tests;
