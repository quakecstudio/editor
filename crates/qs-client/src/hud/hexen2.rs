// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sbar.c, Sbar_Draw, SetChainPosition, DrawFullScreenInfo, DrawLowerBar, CalcAC, Sbar_itoa, Sbar_DrawNum, Sbar_DeathmatchOverlay, Sbar_PuzzlePieceOverlay, Sbar_SmallDeathmatchOverlay, DrawActiveRings, DrawActiveArtifacts, DrawBarArtifactIcon, DrawArtifactInventory, Sbar_DrawPic, Sbar_DrawTransPic, Sbar_DrawSmallString, DrawBarArtifactNumber
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/menu.c, M_DrawCharacter, M_PrintWhite, M_DrawPic, M_DrawTransPic

//! Hexen II's status bar (H2-23): `engine/hexen2/sbar.c`, a bar that slides up from the
//! screen's bottom to show its lower half while `+showinfo` is held, a chain for the health,
//! the two manas, the armour class, the inventory and the artifacts and rings in use, the
//! small and the whole deathmatch overlays and the puzzle pieces.
//!
//! Implements H2-23.

use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_vfs::MissionPack;

use super::{Anchor, HUD_GAME_DEATHMATCH, HudItem, LmpX, Placed, sort_frags};
use crate::class_colors::ClassColors;
use crate::client::Score;

mod puzzles;
mod screen;
mod state;

pub use puzzles::PuzzleNames;
pub use screen::{Hexen2Screen, InfoStrings, Lasted, Printed, Story, TextBreaks};
pub use state::{
    BAR_BUMP_HEIGHT, BAR_TOP_HEIGHT, BAR_TOTAL_HEIGHT, BarOutcome, BarState, INVENTORY_SLOTS,
    Inventory, Showing,
};

/// The bar's width, which `Sbar_DrawPic` centres: "`x+((vid.width-320)>>1)`".
const BAR_WIDTH: i32 = 320;
/// "`#define STAT_MINUS 10`": `sb_nums`' minus, `num_minus`, after `num_0` to `num_9`.
const NUM_MINUS: &str = "num_minus";
/// `Sbar_DrawNum`'s digits' advance.
const NUM_ADVANCE: i32 = 13;
/// `Draw_SmallString`'s advance and `Draw_String`'s.
const SMALL_ADVANCE: i32 = 6;
const CHAR_ADVANCE: i32 = 8;
/// "`#define INV_MAX_ICON 6`": the inventory's icons drawn at once.
const INV_MAX_ICON: usize = 6;
/// `RING_FLIGHT`, `RING_WATER` and `RING_TURNING`; `RING_REGENERATION`'s picture is
/// commented out.
const RING_FLIGHT: i32 = 1;
const RING_WATER: i32 = 2;
const RING_TURNING: i32 = 8;
/// `ART_HASTE`, `ART_INVINCIBILITY` and `ART_TOMEOFPOWER`, `engine/hexen2/quakedef.h`.
const ART_HASTE: i32 = 1;
const ART_INVINCIBILITY: i32 = 2;
const ART_TOMEOFPOWER: i32 = 4;
/// `FL_SPECIAL_ABILITY1` and `FL_SPECIAL_ABILITY2`, `engine/hexen2/server.h`.
const FL_SPECIAL_ABILITY1: i32 = 4_194_304;
const FL_SPECIAL_ABILITY2: i32 = 8_388_608;
/// "`#define ABILITIES_STR_INDEX 400`": the first of the classes' abilities' lines of
/// `strings.txt`, two to a class.
const ABILITIES_STR_INDEX: usize = 400;
/// "`frame = 1 + ((int)(cl.time * 16) & 15)`": the animated icons' 16 frames a second.
const ICON_FRAMES_PER_SECOND: f32 = 16.0;
const ICON_FRAME_MASK: i32 = 15;
/// `DrawActiveRings`' and `DrawActiveArtifacts`' column width and row height from the right.
const ICON_COLUMN: i32 = 50;
const RING_ROW: i32 = 33;
/// `ClassNames`, `engine/hexen2/menu.c`.
const CLASS_NAMES: [&str; 5] = ["Paladin", "Crusader", "Necromancer", "Assassin", "Demoness"];
/// `MAX_PLAYER_CLASS` and `PORTALS_EXTRA_CLASSES`.
const MAX_PLAYER_CLASS: i32 = 5;
const PORTALS_EXTRA_CLASSES: i32 = 1;
/// `AmuletAC`, `BracerAC`, `BreastplateAC` and `HelmetAC` by class.
const AMULET_AC: [i32; 5] = [8, 4, 2, 6, 6];
const BRACER_AC: [i32; 5] = [6, 8, 4, 2, 2];
const BREASTPLATE_AC: [i32; 5] = [2, 6, 8, 4, 4];
const HELMET_AC: [i32; 5] = [4, 2, 6, 8, 8];
/// "`a += cl.v.armor_amulet/5`": each armour's points to a class of armour.
const AC_DIVISOR: f32 = 5.0;
/// "`(mana*18.0)/(float)maxMana+0.5`": the mana vials' height.
const MANA_HEIGHT: f64 = 18.0;
const ROUND: f64 = 0.5;
/// "`26 * (ringhealth/(float)100)`": a ring's health bar's width over its most health.
const RING_BAR: f32 = 26.0;
const RING_MOST: i32 = 100;
/// The deathmatch overlays' frags field, `"%3i"`, and the characters drawn of it.
const FRAG_CHARS: usize = 3;
/// `Draw_Character`'s 130, the king of the hill's mark, and 12, the viewer's.
const KING_MARK: u8 = 130;
const VIEWER_MARK: u8 = 12;
/// "`q_strlcpy (name, str, 40)`": a puzzle piece's name, its terminator included.
const PUZZLE_NAME_BYTES: usize = 39;
/// `Sbar_PuzzlePieceOverlay`'s pieces to a column.
const PUZZLE_COLUMN: usize = 4;
/// `FindPuzzlePieceName`'s name for a piece `puzzles.txt` does not list.
const UNKNOWN_PUZZLE: &[u8] = b"Unknown";

/// The player's edict as `svc_update_inv` sent it, `cl.v`, the fields the bar reads (H2-23.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarValues {
    /// `health` and `max_health`.
    pub health: f32,
    /// `max_health`.
    pub max_health: f32,
    /// `bluemana`, `greenmana` and `max_mana`.
    pub bluemana: f32,
    /// `greenmana`.
    pub greenmana: f32,
    /// `max_mana`.
    pub max_mana: f32,
    /// `intelligence`, `wisdom`, `dexterity`, `strength`, `level` and `experience`.
    pub intelligence: f32,
    /// `wisdom`.
    pub wisdom: f32,
    /// `dexterity`.
    pub dexterity: f32,
    /// `strength`.
    pub strength: f32,
    /// `level`.
    pub level: f32,
    /// `experience`.
    pub experience: f32,
    /// `flags`, whose special abilities the lower bar lists.
    pub flags: f32,
    /// `armor_amulet`, `armor_bracer`, `armor_breastplate` and `armor_helmet`.
    pub armor: Armor,
    /// `ring_flight`, `ring_water`, `ring_turning` and `ring_regeneration`.
    pub rings: [f32; 4],
    /// `rings_active`.
    pub rings_active: f32,
    /// `artifact_active`.
    pub artifact_active: f32,
    /// `cnt_torch` to `cnt_invincibility`, `Inv_GetCount`'s.
    pub counts: [f32; INVENTORY_SLOTS],
}

/// What Hexen II's bar shows of the player (H2-23.2, AGPLAY-2.4): the numbers its top bar
/// draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hexen2Reading {
    /// `cl_playerclass.integer`, from 1.
    pub class: i32,
    /// The health number, -99 at the least.
    pub health: i32,
    /// The armour class, `CalcAC`'s.
    pub armor_class: i32,
    /// The blue and the green mana.
    pub mana: [i32; 2],
    /// The player's level.
    pub level: i32,
    /// Each artifact's count, `cnt_torch` to `cnt_invincibility`.
    pub counts: [i32; INVENTORY_SLOTS],
    /// The puzzle pieces held, each by its full name in `puzzles.txt`, or its short name, its
    /// picture's, when that lists none.
    pub pieces: Vec<Vec<u8>>,
}

/// The artifacts' names, `cnt_torch` to `cnt_invincibility` without `cnt_`, in the order of
/// `svc_update_inv`'s fields (H2-18.10).
const ARTIFACT_NAMES: [&str; INVENTORY_SLOTS] = [
    "torch",
    "h_boost",
    "sh_boost",
    "mana_boost",
    "teleport",
    "tome",
    "summon",
    "invisibility",
    "glyph",
    "haste",
    "blast",
    "polymorph",
    "flight",
    "cubeofforce",
    "invincibility",
];

impl Hexen2Reading {
    /// The class's name as the lower bar writes it, `None` for a number outside 1 to 5.
    #[must_use]
    pub fn class_name(&self) -> Option<&'static str> {
        usize::try_from(self.class.saturating_sub(1))
            .ok()
            .and_then(|i| CLASS_NAMES.get(i))
            .copied()
    }

    /// Each artifact the player carries, by name, with its count.
    pub fn inventory(&self) -> impl Iterator<Item = (&'static str, i32)> + '_ {
        ARTIFACT_NAMES
            .into_iter()
            .zip(self.counts)
            .filter(|&(_, count)| count > 0)
    }
}

/// The four armour pieces' points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Armor {
    /// `armor_amulet`.
    pub amulet: f32,
    /// `armor_bracer`.
    pub bracer: f32,
    /// `armor_breastplate`.
    pub breastplate: f32,
    /// `armor_helmet`.
    pub helmet: f32,
}

/// What Hexen II's status bar reads of the client for a frame (H2-23).
#[derive(Clone, Copy, Debug)]
pub struct Hexen2Bar<'a> {
    /// The 2D layer's width and height, `vid.width` and `vid.height`.
    pub screen: [i32; 2],
    /// `cl.time`.
    pub time: f32,
    /// `host_frametime`, which the bar and the chain move by.
    pub frametime: f32,
    /// `cl.v`.
    pub values: &'a BarValues,
    /// `cl_playerclass.integer`.
    pub class: i32,
    /// `gameflags & GAME_PORTALS`.
    pub mission_pack: MissionPack,
    /// `cl.gametype`.
    pub gametype: i32,
    /// `cl.scores`, `cl.maxclients` of them.
    pub scores: &'a [Score],
    /// Each score's `playerclass`.
    pub classes: &'a [u8],
    /// `cl.viewentity`.
    pub viewentity: usize,
    /// `sv_kingofhill`.
    pub king_of_hill: i32,
    /// `cl.puzzle_pieces`.
    pub puzzle_pieces: &'a [Vec<u8>],
    /// `strings.txt`'s lines and `host_string_count`.
    pub strings: &'a [Vec<u8>],
    /// `puzzles.txt`.
    pub puzzles: &'a PuzzleNames,
    /// `playerTranslation`, `None` without `gfx/player.lmp`.
    pub class_colors: Option<&'a ClassColors>,
    /// `scr_viewsize.integer`.
    pub viewsize: i32,
    /// `BarSpeed.value`.
    pub barspeed: f32,
}

/// The items a bar draws, placed on the 2D layer.
#[derive(Debug, Default)]
struct Drawn {
    items: Vec<Placed>,
    /// `(vid.width-320)>>1`.
    centring: i32,
    /// `vid.height-(int)BarHeight`: the bar's top.
    top: i32,
}

impl Drawn {
    fn push(&mut self, anchor: Anchor, item: HudItem) {
        self.items.push(Placed { anchor, item });
    }

    /// A picture at the screen's `x, y`: `Draw_TransPic`.
    fn screen_pic(&mut self, [x, y]: [i32; 2], path: String) {
        self.push(
            Anchor::Screen,
            HudItem::Lmp {
                path,
                x: LmpX::At(x),
                y,
            },
        );
    }

    /// A place on the bar on the screen.
    fn on_bar(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        [x.saturating_add(self.centring), y.saturating_add(self.top)]
    }

    /// `Sbar_DrawPic` and `Sbar_DrawTransPic`: "`Draw_PicCropped (x+((vid.width-320)>>1),
    /// y+(vid.height-(int)BarHeight), pic)`".
    fn pic(&mut self, at: [i32; 2], path: impl Into<String>) {
        self.screen_pic(self.on_bar(at), path.into());
    }

    /// A `gfx.wad` picture on the bar.
    fn wad_pic(&mut self, at: [i32; 2], name: &str) {
        let [x, y] = self.on_bar(at);
        self.push(
            Anchor::Screen,
            HudItem::Pic {
                name: name.to_owned(),
                x,
                y,
            },
        );
    }

    /// `Sbar_DrawSmallString`.
    fn small_string(&mut self, at: [i32; 2], text: &[u8]) {
        let [mut x, y] = self.on_bar(at);
        for &ch in text {
            self.push(Anchor::Screen, HudItem::SmallChar { x, y, ch });
            x = x.saturating_add(SMALL_ADVANCE);
        }
    }

    /// `Draw_Character` at the screen's `x, y`.
    fn char(&mut self, [x, y]: [i32; 2], ch: u8) {
        self.push(Anchor::Screen, HudItem::Char { x, y, ch });
    }

    /// `Draw_String` from `anchor`: each byte through `Draw_Character`'s `unsigned int`, a byte
    /// past 127 a negative `char` that "`num &= 511`" makes the second half's.
    fn string(&mut self, anchor: Anchor, [x, y]: [i32; 2], text: &[u8]) {
        let mut x = x;
        for &ch in text {
            let item = if ch.is_ascii() {
                HudItem::Char { x, y, ch }
            } else {
                HudItem::HighChar { x, y, ch }
            };
            self.push(anchor, item);
            x = x.saturating_add(CHAR_ADVANCE);
        }
    }

    /// `Sbar_DrawNum`: `Sbar_itoa`'s digits, the last `digits` of them, centred on `digits`
    /// when fewer, each a `num_*` picture 13 apart.
    fn num(&mut self, [x, y]: [i32; 2], number: i32, digits: usize) {
        let text = number.to_string();
        let l = text.len();
        let shown = text.get(l.saturating_sub(digits)..).unwrap_or_default();
        let mut x = x;
        if l < digits {
            let short = i32::try_from(digits.saturating_sub(l)).unwrap_or(0);
            x = x.saturating_add(short.saturating_mul(NUM_ADVANCE).wrapping_div(2));
        }
        for ch in shown.bytes() {
            let name = if ch == b'-' {
                NUM_MINUS.to_owned()
            } else {
                format!("num_{}", char::from(ch))
            };
            self.wad_pic([x, y], &name);
            x = x.saturating_add(NUM_ADVANCE);
        }
    }

    /// `DrawBarArtifactIcon`: the artifact's picture and, with any, its count.
    fn artifact(&mut self, at: [i32; 2], artifact: u8, values: &BarValues) {
        let Some(&count) = values.counts.get(usize::from(artifact)) else {
            return;
        };
        self.pic(at, format!("gfx/arti{artifact:02}.lmp"));
        let count = float_to_int(count);
        if count > 0 {
            let [x, y] = at;
            let [dx, dy] = ARTIFACT_COUNT;
            self.artifact_number([x.saturating_add(dx), y.saturating_add(dy)], count);
        }
    }

    /// `DrawBarArtifactNumber`: the tens of a count of 10 or more 4 to the left, then the
    /// units, each an `artinum` picture.
    fn artifact_number(&mut self, [x, y]: [i32; 2], number: i32) {
        if number >= DECIMAL {
            let tens = number
                .checked_rem(ARTIFACT_COUNT_SPAN)
                .unwrap_or(0)
                .checked_div(DECIMAL)
                .unwrap_or(0);
            self.pic(
                [x.saturating_sub(TENS_LEFT), y],
                format!("gfx/artinum{tens}.lmp"),
            );
        }
        let units = number.checked_rem(DECIMAL).unwrap_or(0);
        self.pic([x, y], format!("gfx/artinum{units}.lmp"));
    }

    /// A player's colours as the overlays draw them, two fills `width` wide at `x, y`.
    fn colors(&mut self, [x, y]: [i32; 2], width: i32, [top, bottom]: [i32; 2]) {
        for (y, color) in [(y, top), (y.saturating_add(FILL_HEIGHT), bottom)] {
            self.push(
                Anchor::Screen,
                HudItem::Fill {
                    x,
                    y,
                    w: width,
                    h: FILL_HEIGHT,
                    color,
                },
            );
        }
    }
}

impl BarValues {
    /// What the top bar shows for `class` with the mission pack or without
    /// ([`Hexen2Reading`]).
    #[must_use]
    pub fn reading(
        &self,
        class: i32,
        mission_pack: MissionPack,
        pieces: Vec<Vec<u8>>,
    ) -> Hexen2Reading {
        Hexen2Reading {
            class,
            health: if self.health < int_to_float(LEAST_HEALTH) {
                LEAST_HEALTH
            } else {
                float_to_int(self.health)
            },
            armor_class: self.armor_class(class, mission_pack),
            mana: [self.mana(self.bluemana), self.mana(self.greenmana)],
            level: float_to_int(self.level),
            counts: self.counts.map(float_to_int),
            pieces,
        }
    }

    /// `CalcAC` for `class`, `cl_playerclass.integer`: each piece's class bonus and its points
    /// over 5, added in float and cut to an `int` each time; a class outside 1 to 5 the
    /// Crusader's, "`playerClass = 1; // Default to paladin`".
    fn armor_class(&self, class: i32, mission_pack: MissionPack) -> i32 {
        let mut index = class.saturating_sub(1);
        if !(0..MAX_PLAYER_CLASS).contains(&index) {
            index = 1;
        }
        let last = match mission_pack {
            MissionPack::Present => MAX_PLAYER_CLASS,
            MissionPack::Absent => MAX_PLAYER_CLASS.saturating_sub(PORTALS_EXTRA_CLASSES),
        };
        if index > last {
            index = 1;
        }
        let index = usize::try_from(index).unwrap_or(1);
        let armor = &self.armor;
        let mut a = 0_i32;
        for (points, table) in [
            (armor.amulet, AMULET_AC),
            (armor.bracer, BRACER_AC),
            (armor.breastplate, BREASTPLATE_AC),
            (armor.helmet, HELMET_AC),
        ] {
            if points > 0.0 {
                a = a.saturating_add(table.get(index).copied().unwrap_or(0));
                a = float_to_int(int_to_float(a) + points / AC_DIVISOR);
            }
        }
        a
    }

    /// A mana "`if (mana < 0) mana = 0; else if (mana > maxMana) mana = maxMana;`".
    fn mana(&self, mana: f32) -> i32 {
        let most = float_to_int(self.max_mana);
        let mana = float_to_int(mana);
        if mana < 0 { 0 } else { mana.min(most) }
    }
}

/// `1 + ((int)(cl.time * 16) & 15)`: an animated icon's frame.
fn icon_frame(time: f32) -> i32 {
    (float_to_int(time * ICON_FRAMES_PER_SECOND) & ICON_FRAME_MASK).saturating_add(1)
}

/// The bar's pictures that are not animated, numbered or a puzzle piece's.
const PICTURES: [&str; 32] = [
    "gfx/topbumpl.lmp",
    "gfx/topbumpm.lmp",
    "gfx/topbumpr.lmp",
    "gfx/topbar1.lmp",
    "gfx/topbar2.lmp",
    "gfx/bmana.lmp",
    "gfx/bmanacov.lmp",
    "gfx/gmana.lmp",
    "gfx/gmanacov.lmp",
    "gfx/hpchain.lmp",
    "gfx/hpgem.lmp",
    "gfx/chnlcov.lmp",
    "gfx/chnrcov.lmp",
    "gfx/bmmana.lmp",
    "gfx/gmmana.lmp",
    "gfx/btmbar1.lmp",
    "gfx/btmbar2.lmp",
    "gfx/armor1.lmp",
    "gfx/armor2.lmp",
    "gfx/armor3.lmp",
    "gfx/armor4.lmp",
    "gfx/ring_f.lmp",
    "gfx/ring_w.lmp",
    "gfx/ring_t.lmp",
    "gfx/ring_r.lmp",
    "gfx/ringhlth.lmp",
    "gfx/rhlthcvr.lmp",
    "gfx/rhlthcv2.lmp",
    "gfx/artisel.lmp",
    "gfx/menu/title8.lmp",
    "gfx/cport1.lmp",
    "gfx/cport2.lmp",
];
/// The animated icons, each of 16 frames from 1.
const ANIMATED: [&str; 6] = ["rngtrn", "rngwtr", "rngfly", "pwrbook", "durhst", "durshd"];
/// The class portraits after the first two, which [`PICTURES`] lists.
const MORE_PORTRAITS: [&str; 3] = ["gfx/cport3.lmp", "gfx/cport4.lmp", "gfx/cport5.lmp"];

impl Hexen2Bar<'_> {
    /// Every picture the bar may draw, which `Draw_CachePic` loads as it first draws each:
    /// the bar's, the 16 frames of each animated icon, each artifact's and count digit's,
    /// and each piece of `puzzles`'.
    #[must_use]
    pub fn pictures(puzzles: &PuzzleNames) -> Vec<String> {
        let frames = ANIMATED.iter().flat_map(|name| {
            (1..=ICON_FRAME_MASK.saturating_add(1)).map(move |n| format!("gfx/{name}{n}.lmp"))
        });
        let artifacts = (0..INVENTORY_SLOTS).map(|n| format!("gfx/arti{n:02}.lmp"));
        let digits = (0..DECIMAL).map(|n| format!("gfx/artinum{n}.lmp"));
        let pieces = puzzles.short_names().map(puzzle_pic);
        PICTURES
            .iter()
            .chain(&MORE_PORTRAITS)
            .map(|&name| name.to_owned())
            .chain(frames)
            .chain(artifacts)
            .chain(digits)
            .chain(pieces)
            .collect()
    }

    /// The class `DrawLowerBar` names and pictures: `cl_playerclass.integer`, the Paladin's
    /// outside 1 to 5 and for the mission pack's class without it.
    fn lower_class(&self) -> i32 {
        let class = self.class;
        if !(1..=MAX_PLAYER_CLASS).contains(&class) {
            return 1;
        }
        let last = match self.mission_pack {
            MissionPack::Present => MAX_PLAYER_CLASS,
            MissionPack::Absent => MAX_PLAYER_CLASS.saturating_sub(PORTALS_EXTRA_CLASSES),
        };
        if class > last {
            return 1;
        }
        class
    }

    /// `Sbar_Draw` (H2-23.2 to H2-23.7): the inventory, the active rings and artifacts, the
    /// overlays, then the bar moved toward its target and drawn at its height. `state`'s
    /// inventory may close and choose what to send, `Inv_Update`.
    #[must_use]
    pub fn status_bar(&self, state: &mut BarState) -> Vec<Placed> {
        let [width, height] = self.screen;
        let mut out = Drawn {
            items: Vec::new(),
            centring: width.saturating_sub(BAR_WIDTH) >> 1,
            top: height.saturating_sub(float_to_int(state.height())),
        };
        self.artifact_inventory(state, &mut out);
        let ring_row = self.active_rings(&mut out);
        self.active_artifacts(ring_row, &mut out);
        match (state.dm(), self.gametype == HUD_GAME_DEATHMATCH) {
            (Showing::Shown, true) => self.deathmatch_overlay(&mut out),
            (Showing::Shown, false) => self.puzzle_overlay(&mut out),
            (Showing::Hidden, true) => self.small_deathmatch_overlay(state, &mut out),
            (Showing::Hidden, false) => {}
        }
        state.move_bar(self.barspeed, self.frametime);
        out.top = height.saturating_sub(float_to_int(state.height()));
        for (path, at) in TOP_BUMPS {
            out.pic(at, path);
        }
        let v = self.values;
        if state.height() < 0.0 && self.viewsize <= VIEWSIZE_FULL_INFO {
            state.set_chain(v.health, v.max_health, (Chain::Immediate, self.frametime));
            self.full_screen_info(state, &mut out);
            return out.items;
        }
        for (path, at) in TOP_BAR {
            out.pic(at, path);
        }
        let [text_x, text_y] = MANA_TEXT;
        for ((x, vial), mana) in MANA_VIALS.into_iter().zip([v.bluemana, v.greenmana]) {
            let mana = v.mana(mana);
            let text = format!("{mana:0MANA_DIGITS$}");
            out.small_string([x.saturating_add(text_x), text_y], text.as_bytes());
            if mana != 0 {
                // "`26-(int)((mana*18.0)/(float)maxMana+0.5)`", in double.
                let most = f64::from(int_to_float(float_to_int(v.max_mana)));
                let rise = double_to_int(f64::from(mana) * MANA_HEIGHT / most + ROUND);
                out.pic(
                    [x, MANA_VIAL_BOTTOM.saturating_sub(rise)],
                    format!("gfx/{vial}mana.lmp"),
                );
                out.pic([x, MANA_COVER_Y], format!("gfx/{vial}manacov.lmp"));
            }
        }
        let reading = v.reading(self.class, self.mission_pack, Vec::new());
        out.num(HEALTH_NUM, reading.health, HEALTH_DIGITS);
        state.set_chain(v.health, v.max_health, (Chain::Eased, self.frametime));
        let chain = float_to_int(state.chain());
        let links = CHAIN_LEFT.saturating_add(chain & CHAIN_LINK_MASK);
        out.pic([links, CHAIN_Y], "gfx/hpchain.lmp");
        out.pic([CHAIN_LEFT.saturating_add(chain), GEM_Y], "gfx/hpgem.lmp");
        for (path, at) in CHAIN_COVERS {
            out.pic(at, path);
        }
        out.num(ARMOR_CLASS_NUM, reading.armor_class, ARMOR_CLASS_DIGITS);
        if state.height() > BAR_TOP_HEIGHT {
            self.lower_bar(&mut out);
        }
        if let Some(artifact) = state.inventory().current() {
            out.artifact(CURRENT_ARTIFACT, artifact, v);
        }
        out.items
    }

    /// `DrawFullScreenInfo`: the manas, the health and the current item over a bar sunk below
    /// the screen.
    fn full_screen_info(&self, state: &BarState, out: &mut Drawn) {
        let v = self.values;
        let y = float_to_int(state.height() - FULL_INFO_DROP);
        let below = |[x, dy]: [i32; 2]| [x, y.saturating_add(dy)];
        for ((path, icon, text), mana) in FULL_INFO_MANAS.into_iter().zip([v.bluemana, v.greenmana])
        {
            out.pic(below(icon), path);
            let text_bytes = format!("{:0MANA_DIGITS$}", v.mana(mana));
            out.small_string(below(text), text_bytes.as_bytes());
        }
        out.num(
            below(FULL_INFO_HEALTH),
            float_to_int(v.health),
            HEALTH_DIGITS,
        );
        if let Some(artifact) = state.inventory().current() {
            out.artifact(below(FULL_INFO_ARTIFACT), artifact, v);
        }
    }

    /// `DrawLowerBar`: the class, its stats and abilities, its portrait, the armour, the
    /// rings' health and the puzzle pieces.
    fn lower_bar(&self, out: &mut Drawn) {
        let v = self.values;
        let class = self.lower_class();
        let class_index = usize::try_from(class.saturating_sub(1)).unwrap_or(0);
        for (path, at) in BOTTOM_BAR {
            out.pic(at, path);
        }
        let name = CLASS_NAMES.get(class_index).copied().unwrap_or_default();
        out.small_string(CLASS_NAME, name.as_bytes());
        let stats = [v.intelligence, v.wisdom, v.dexterity, v.strength, v.level];
        for ((label, [x, y]), value) in STATS.into_iter().zip(stats) {
            out.small_string([x, y], label.as_bytes());
            let text = format!("{:02}", float_to_int(value));
            out.small_string([x.saturating_add(STAT_VALUE_X), y], text.as_bytes());
        }
        out.small_string(EXPERIENCE_LABEL, b"exp");
        let experience = format!("{:0EXPERIENCE_DIGITS$}", float_to_int(v.experience));
        out.small_string(EXPERIENCE_VALUE, experience.as_bytes());
        out.small_string(ABILITIES_LABEL, b"abilities");
        let first = ABILITIES_STR_INDEX.saturating_add(class_index.saturating_mul(2));
        if first.saturating_add(1) < self.strings.len() {
            let flags = float_to_int(v.flags);
            for (line, (flag, at)) in (first..).zip(ABILITIES) {
                if flags & flag != 0
                    && let Some(text) = self.strings.get(line)
                {
                    out.small_string(at, text);
                }
            }
        }
        out.pic(PORTRAIT, format!("gfx/cport{class}.lmp"));
        let armor = &v.armor;
        let pieces = [armor.helmet, armor.amulet, armor.breastplate, armor.bracer];
        for (n, (points, (icon, text))) in (1..).zip(pieces.into_iter().zip(ARMOR_PLACES)) {
            if points > 0.0 {
                out.pic(icon, format!("gfx/armor{n}.lmp"));
                let points = format!("+{}", float_to_int(points));
                out.small_string(text, points.as_bytes());
            }
        }
        for ((ring, (x, cover_x)), (pic, cover)) in v.rings.iter().zip(RING_PLACES).zip(RING_PICS) {
            if *ring > 0.0 {
                out.pic([x, RING_Y], pic);
                let health = float_to_int(*ring).min(RING_MOST);
                let share = RING_BAR * (int_to_float(health) / int_to_float(RING_MOST));
                let bar_x = cover_x.saturating_sub(float_to_int(share));
                out.pic([bar_x, RING_HEALTH_Y], "gfx/ringhlth.lmp");
                out.pic([cover_x, RING_HEALTH_Y], cover);
            }
        }
        let held = self.puzzle_pieces.iter().filter(|n| !n.is_empty());
        for (piece, name) in (0_usize..).zip(held) {
            let column = i32::try_from(piece.checked_rem(PUZZLE_COLUMN).unwrap_or(0)).unwrap_or(0);
            let x = PIECES_LEFT.saturating_add(column.saturating_mul(PIECE_SPACING));
            let [first, second] = PIECE_ROWS;
            let y = if piece < PUZZLE_COLUMN { first } else { second };
            out.pic([x, y], puzzle_pic(name));
        }
    }

    /// `DrawActiveRings`: each ring in use animated down the screen's right edge, turning,
    /// water then flight; the row below the last.
    fn active_rings(&self, out: &mut Drawn) -> i32 {
        let [width, _] = self.screen;
        let mut ring_row = 1_i32;
        let flag = float_to_int(self.values.rings_active);
        let frame = icon_frame(self.time);
        for (bit, name) in [
            (RING_TURNING, "rngtrn"),
            (RING_WATER, "rngwtr"),
            (RING_FLIGHT, "rngfly"),
        ] {
            if flag & bit != 0 {
                let path = format!("gfx/{name}{frame}.lmp");
                out.screen_pic([width.saturating_sub(ICON_COLUMN), ring_row], path);
                ring_row = ring_row.saturating_add(RING_ROW);
            }
        }
        ring_row
    }

    /// `DrawActiveArtifacts`: the tome, haste and invincibility in use along the top from
    /// the right, a column further left when a ring is shown.
    fn active_artifacts(&self, ring_row: i32, out: &mut Drawn) {
        let [width, _] = self.screen;
        let mut art_col = ICON_COLUMN;
        if ring_row != 1 {
            art_col = art_col.saturating_add(ICON_COLUMN);
        }
        let flag = float_to_int(self.values.artifact_active);
        let frame = icon_frame(self.time);
        for (bit, name) in [
            (ART_TOMEOFPOWER, "pwrbook"),
            (ART_HASTE, "durhst"),
            (ART_INVINCIBILITY, "durshd"),
        ] {
            if flag & bit != 0 {
                let path = format!("gfx/{name}{frame}.lmp");
                out.screen_pic([width.saturating_sub(art_col), 1], path);
                art_col = art_col.saturating_add(ICON_COLUMN);
            }
        }
    }

    /// `DrawArtifactInventory`: past its hide time or empty the inventory is closed through
    /// `Inv_Update (false)`; open, up to six icons from its start, the selected one marked.
    fn artifact_inventory(&self, state: &mut BarState, out: &mut Drawn) {
        if state.hide_time() < self.time {
            state.update(Update::Closing);
            return;
        }
        if state.open() == Showing::Hidden {
            return;
        }
        let inventory = *state.inventory();
        if inventory.count() == 0 {
            state.update(Update::Closing);
            return;
        }
        let y = if state.height() < 0.0 {
            float_to_int(state.height() - INVENTORY_DROP)
        } else {
            INVENTORY_ROW
        };
        let mut x = INVENTORY_LEFT;
        let [mark_x, mark_y] = SELECTION_MARK;
        for i in 0..INV_MAX_ICON.min(inventory.count()) {
            let Some((at, artifact)) = inventory.shown(i) else {
                break;
            };
            if Some(at) == inventory.selected() {
                let mark = [x.saturating_add(mark_x), y.saturating_add(mark_y)];
                out.pic(mark, "gfx/artisel.lmp");
            }
            out.artifact([x, y], artifact, self.values);
            x = x.saturating_add(INVENTORY_SPACING);
        }
    }

    /// The deathmatch overlays' frags, in `"%3i"`, the first three characters.
    fn frags(score: &Score) -> Vec<u8> {
        let mut text = format!("{:FRAG_CHARS$}", score.frags).into_bytes();
        text.truncate(FRAG_CHARS);
        text
    }

    /// `FindColor` for slot `k` from `before`.
    fn colors(&self, k: usize, before: [i32; 2]) -> [i32; 2] {
        let class = self.classes.get(k).copied().unwrap_or(0);
        let colors = self.scores.get(k).map_or(0, |s| s.colors);
        match self.class_colors {
            Some(table) => table.find_color(class, colors, before),
            None if class == 0 => [0, 0],
            None => before,
        }
    }

    /// Whether slot `k` is the king of the hill, `k == sv_kingofhill`.
    fn king(&self, k: usize) -> bool {
        i32::try_from(k).is_ok_and(|k| k == self.king_of_hill)
    }

    /// `Sbar_DeathmatchOverlay` alone, as `SB_IntermissionOverlay` draws it in deathmatch
    /// (H2-24.5).
    #[must_use]
    pub fn deathmatch_scores(&self) -> Vec<Placed> {
        let mut out = Drawn::default();
        self.deathmatch_overlay(&mut out);
        out.items
    }

    /// `Sbar_DeathmatchOverlay`: the title, then each player from 62 down in the centred
    /// column at 80, their colours, frags, marks and name, while a row fits the screen.
    fn deathmatch_overlay(&self, out: &mut Drawn) {
        let [width, height] = self.screen;
        out.push(
            Anchor::Centered,
            HudItem::Lmp {
                path: "gfx/menu/title8.lmp".to_owned(),
                x: LmpX::Centred,
                y: 0,
            },
        );
        let x = DM_LEFT.saturating_add(width.saturating_sub(BAR_WIDTH) >> 1);
        let mut y = DM_TOP;
        let mut colors = [0, 0];
        for k in sort_frags(self.scores) {
            if y.saturating_add(PLAYER_ROW) >= height {
                break;
            }
            let Some(score) = self.scores.get(k) else {
                continue;
            };
            colors = self.colors(k, colors);
            out.colors([x, y], DM_FILL_WIDTH, colors);
            let row = y.saturating_sub(1);
            if self.king(k) {
                out.char([x.saturating_add(DM_KING_X), row], KING_MARK);
            }
            for (ch, dx) in Self::frags(score).into_iter().zip(DM_FRAGS_X) {
                out.char([x.saturating_add(dx), row], ch);
            }
            if k.saturating_add(1) == self.viewentity {
                out.char([x.saturating_add(DM_VIEWER_X), row], VIEWER_MARK);
            }
            let name_at = [x.saturating_add(DM_NAME_X), y];
            out.string(Anchor::Screen, name_at, &score.name);
            y = y.saturating_add(PLAYER_ROW);
        }
    }

    /// `Sbar_SmallDeathmatchOverlay`: with `dm_mode` 1 up to eight players from 46 down at the
    /// left, with 2 up to four just above a bar at its top height; the viewer's frags in the
    /// second half of the font.
    fn small_deathmatch_overlay(&self, state: &mut BarState, out: &mut Drawn) {
        // "`if (!DMMode.integer) return; if (DMMode.integer > 2) DMMode.integer = 2;`"
        let mode = state.dm_mode();
        if mode == 0 {
            return;
        }
        #[expect(
            clippy::float_cmp_const,
            reason = "spec H2-23.6: C's exact `BarHeight != BAR_TOP_HEIGHT`"
        )]
        if mode == 2 && state.height() != BAR_TOP_HEIGHT {
            return;
        }
        let [_, height] = self.screen;
        let (most, mut y) = if mode == 1 {
            (SMALL_DM_PLAYERS, SMALL_DM_TOP)
        } else {
            let y = float_to_int(int_to_float(height) - BAR_TOP_HEIGHT);
            (SMALL_DM_PLAYERS_LOW, y)
        };
        let x = SMALL_DM_LEFT;
        let mut colors = [0, 0];
        for k in sort_frags(self.scores).into_iter().take(most) {
            let Some(score) = self.scores.get(k) else {
                continue;
            };
            colors = self.colors(k, colors);
            out.colors([x, y], SMALL_DM_FILL_WIDTH, colors);
            let row = y.saturating_sub(1);
            let viewer = k.saturating_add(1) == self.viewentity;
            for (ch, dx) in Self::frags(score).into_iter().zip(SMALL_DM_FRAGS_X) {
                let at = x.saturating_add(dx);
                let item = if viewer {
                    HudItem::HighChar { x: at, y: row, ch }
                } else {
                    HudItem::Char { x: at, y: row, ch }
                };
                out.push(Anchor::Screen, item);
            }
            if self.king(k) {
                out.char([x.saturating_add(SMALL_DM_KING_X), row], KING_MARK);
            }
            y = y.saturating_add(PLAYER_ROW);
        }
    }

    /// `Sbar_PuzzlePieceOverlay`: the pieces held, the first four down the left with their
    /// names beside them, the rest down the right with their names below and to the left.
    /// `M_PrintWhite` draws each byte as `Draw_String` does.
    fn puzzle_overlay(&self, out: &mut Drawn) {
        let mut y = PUZZLE_TOP;
        let held = self.puzzle_pieces.iter().filter(|n| !n.is_empty());
        for (piece, name) in held.enumerate() {
            if piece == PUZZLE_COLUMN {
                y = PUZZLE_TOP;
            }
            let mut text = self.puzzles.find(name).unwrap_or(UNKNOWN_PUZZLE).to_vec();
            text.truncate(PUZZLE_NAME_BYTES);
            let (pic_x, text_at) = if piece < PUZZLE_COLUMN {
                (PUZZLE_LEFT, [PUZZLE_LEFT_TEXT, y])
            } else {
                let wide = i32::try_from(text.len())
                    .unwrap_or(0)
                    .saturating_mul(CHAR_ADVANCE);
                let x = PUZZLE_RIGHT_TEXT_END.saturating_sub(wide);
                (PUZZLE_RIGHT, [x, y.saturating_add(PUZZLE_RIGHT_TEXT_DROP)])
            };
            out.push(
                Anchor::Centered,
                HudItem::Lmp {
                    path: puzzle_pic(name),
                    x: LmpX::At(pic_x),
                    y,
                },
            );
            out.string(Anchor::Centered, text_at, &text);
            y = y.saturating_add(PUZZLE_ROW);
        }
    }
}

/// `scr_viewsize.integer <= 120`: the sizes at which a sunk bar shows the full-screen info.
const VIEWSIZE_FULL_INFO: i32 = 120;
/// "`y = BarHeight-37`": the full-screen info's row.
const FULL_INFO_DROP: f32 = 37.0;
/// "`y = BarHeight-34`": the inventory's row over a sunk bar.
const INVENTORY_DROP: f32 = 34.0;

/// "`va("gfx/puzzle/%s.lmp", cl.puzzle_pieces[i])`".
fn puzzle_pic(name: &[u8]) -> String {
    format!("gfx/puzzle/{}.lmp", String::from_utf8_lossy(name))
}

// The bar's layout, as `sbar.c` places each picture and string: on the bar, from its left
// edge and its top, unless a name says the screen's.

/// `Sbar_Draw`'s bumps above the bar, drawn at every height.
const TOP_BUMPS: [(&str, [i32; 2]); 3] = [
    ("gfx/topbumpl.lmp", [0, -23]),
    ("gfx/topbumpm.lmp", [138, -8]),
    ("gfx/topbumpr.lmp", [269, -23]),
];
/// The top bar's two halves.
const TOP_BAR: [(&str, [i32; 2]); 2] = [("gfx/topbar1.lmp", [0, 0]), ("gfx/topbar2.lmp", [160, 0])];
/// The blue and green manas: each vial's left edge and its pictures' letter.
const MANA_VIALS: [(i32, &str); 2] = [(190, "b"), (232, "g")];
/// The mana's text from its vial's left edge, "`Sbar_DrawSmallString(201, 22, tempStr)`".
const MANA_TEXT: [i32; 2] = [11, 22];
/// "`26-(int)(...)`": a full vial's top, and its cover's row.
const MANA_VIAL_BOTTOM: i32 = 26;
const MANA_COVER_Y: i32 = 27;
/// The health's and the armour class's numbers and their digits.
const HEALTH_NUM: [i32; 2] = [58, 14];
const HEALTH_DIGITS: usize = 3;
const ARMOR_CLASS_NUM: [i32; 2] = [105, 14];
const ARMOR_CLASS_DIGITS: usize = 2;
/// "`if (cl.v.health < -99) Sbar_DrawNum(58, 14, -99, 3)`".
const LEAST_HEALTH: i32 = -99;
/// The chain's and the gem's left edge and rows; the chain's links repeat every 8 pixels,
/// "`45+((int)ChainPosition&7)`".
const CHAIN_LEFT: i32 = 45;
const CHAIN_Y: i32 = 38;
const GEM_Y: i32 = 36;
const CHAIN_LINK_MASK: i32 = 7;
/// The covers over the chain's ends.
const CHAIN_COVERS: [(&str, [i32; 2]); 2] = [
    ("gfx/chnlcov.lmp", [43, 36]),
    ("gfx/chnrcov.lmp", [267, 36]),
];
/// The current artifact on the top bar.
const CURRENT_ARTIFACT: [i32; 2] = [144, 3];
/// `DrawFullScreenInfo`'s mana icons and texts from its row, blue then green, its health and
/// its current artifact.
const FULL_INFO_MANAS: [(&str, [i32; 2], [i32; 2]); 2] = [
    ("gfx/bmmana.lmp", [3, 0], [10, 6]),
    ("gfx/gmmana.lmp", [3, 18], [10, 24]),
];
const FULL_INFO_HEALTH: [i32; 2] = [38, 18];
const FULL_INFO_ARTIFACT: [i32; 2] = [288, 7];
/// "`%03d`": the manas' digits.
const MANA_DIGITS: usize = 3;
/// `DrawBarArtifactIcon`'s count from the icon, "`DrawBarArtifactNumber(x+20, y+21, ...)`".
const ARTIFACT_COUNT: [i32; 2] = [20, 21];
/// `DrawBarArtifactNumber`: a count's digits' base, the most it shows, "`(number%100)/10`",
/// and the tens' place left of the units.
const DECIMAL: i32 = 10;
const ARTIFACT_COUNT_SPAN: i32 = 100;
const TENS_LEFT: i32 = 4;
/// `DrawArtifactInventory`: the first icon's left edge, the icons' spacing, the row above a
/// raised bar, "`y = -37`", and `artisel`'s place from its icon.
const INVENTORY_LEFT: i32 = 64;
const INVENTORY_SPACING: i32 = 33;
const INVENTORY_ROW: i32 = -37;
const SELECTION_MARK: [i32; 2] = [9, -12];
/// `DrawLowerBar`'s halves.
const BOTTOM_BAR: [(&str, [i32; 2]); 2] =
    [("gfx/btmbar1.lmp", [0, 46]), ("gfx/btmbar2.lmp", [160, 46])];
/// The class's name.
const CLASS_NAME: [i32; 2] = [11, 48];
/// The stats' labels, `intelligence`, `wisdom`, `dexterity`, `strength` and `level`, each
/// value "`%02d`" 22 to the right.
const STATS: [(&str, [i32; 2]); 5] = [
    ("int", [11, 58]),
    ("wis", [11, 64]),
    ("dex", [11, 70]),
    ("str", [58, 58]),
    ("lvl", [58, 64]),
];
const STAT_VALUE_X: i32 = 22;
/// "`exp`" and the experience, "`%06d`".
const EXPERIENCE_LABEL: [i32; 2] = [58, 70];
const EXPERIENCE_VALUE: [i32; 2] = [80, 70];
const EXPERIENCE_DIGITS: usize = 6;
/// "`abilities`" and each ability's flag and line.
const ABILITIES_LABEL: [i32; 2] = [11, 79];
const ABILITIES: [(i32, [i32; 2]); 2] = [
    (FL_SPECIAL_ABILITY1, [8, 89]),
    (FL_SPECIAL_ABILITY2, [8, 96]),
];
/// The class's portrait.
const PORTRAIT: [i32; 2] = [134, 50];
/// The armour pieces' pictures and points, helmet, amulet, breastplate and bracer, which are
/// `armor1` to `armor4`.
const ARMOR_PLACES: [([i32; 2], [i32; 2]); 4] = [
    ([164, 115], [168, 136]),
    ([205, 115], [208, 136]),
    ([246, 115], [249, 136]),
    ([285, 115], [288, 136]),
];
/// The rings' pictures' left edges and their health bars' covers' right edges, flight,
/// water, turning and regeneration, and the two rows.
const RING_PLACES: [(i32, i32); 4] = [(6, 35), (44, 73), (81, 110), (119, 148)];
const RING_PICS: [(&str, &str); 4] = [
    ("gfx/ring_f.lmp", "gfx/rhlthcvr.lmp"),
    ("gfx/ring_w.lmp", "gfx/rhlthcvr.lmp"),
    ("gfx/ring_t.lmp", "gfx/rhlthcvr.lmp"),
    ("gfx/ring_r.lmp", "gfx/rhlthcv2.lmp"),
];
const RING_Y: i32 = 119;
const RING_HEALTH_Y: i32 = 142;
/// The puzzle pieces held: the first's left edge, their spacing and the two rows.
const PIECES_LEFT: i32 = 194;
const PIECE_SPACING: i32 = 31;
const PIECE_ROWS: [i32; 2] = [51, 82];
/// The overlays' players' rows' spacing and their colours' fills' height, and the frags'
/// characters from the fills' left edge.
const PLAYER_ROW: i32 = 10;
const FILL_HEIGHT: i32 = 4;
/// `Sbar_DeathmatchOverlay`: its column from the bar's left edge, its first row, the fills'
/// width, the frags', the king's and the viewer's marks' and the name's places from it.
const DM_LEFT: i32 = 80;
const DM_TOP: i32 = 62;
const DM_FILL_WIDTH: i32 = 40;
const DM_FRAGS_X: [i32; FRAG_CHARS] = [8, 16, 24];
const DM_KING_X: i32 = -12;
const DM_VIEWER_X: i32 = -8;
const DM_NAME_X: i32 = 64;
/// `Sbar_SmallDeathmatchOverlay`: its column, `dm_mode` 1's first row and players, 2's
/// players, the fills' width and the frags' and the king's places from the column.
const SMALL_DM_LEFT: i32 = 10;
const SMALL_DM_TOP: i32 = 46;
const SMALL_DM_PLAYERS: usize = 8;
const SMALL_DM_PLAYERS_LOW: usize = 4;
const SMALL_DM_FILL_WIDTH: i32 = 28;
const SMALL_DM_FRAGS_X: [i32; FRAG_CHARS] = [2, 10, 18];
const SMALL_DM_KING_X: i32 = 30;
/// `Sbar_PuzzlePieceOverlay`: the first row, the rows' spacing, the left column's picture and
/// name, the right column's picture, its names' right end, "`310-32-3`", and their drop.
const PUZZLE_TOP: i32 = 40;
const PUZZLE_ROW: i32 = 32;
const PUZZLE_LEFT: i32 = 10;
const PUZZLE_LEFT_TEXT: i32 = 45;
const PUZZLE_RIGHT: i32 = 310 - 32;
const PUZZLE_RIGHT_TEXT_END: i32 = PUZZLE_RIGHT - 3;
const PUZZLE_RIGHT_TEXT_DROP: i32 = 18;

pub(crate) use state::{Chain, Update};

#[cfg(test)]
mod tests;
