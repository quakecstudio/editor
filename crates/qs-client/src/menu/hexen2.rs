// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/menu.c, M_ToggleMenu_f, M_BuildBigCharWidth, M_DrawBigCharacter, M_DrawBigString, ScrollTitle, M_Main_Draw, M_Main_Key, M_Difficulty_Draw, M_NewMissionPackGame, M_Difficulty_Key, M_Class_Draw, M_Class_Key, M_Menu_SinglePlayer_f, M_SinglePlayer_Draw, M_SinglePlayer_Key, M_ScanSaves, M_Load_Draw, M_Save_Draw, M_Load_Key, M_Save_Key, M_Menu_Options_f, M_AdjustSliders, M_DrawSlider, M_DrawCheckbox, M_Options_Draw, M_Options_Key, M_Keys_Draw, M_Keys_Key, M_Keybind, M_Help_Draw, M_Help_Key, M_Menu_Quit_f, M_Quit_Key, M_Quit_Draw, M_Init, M_Draw, M_Keydown
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, Draw_BigCharacter, Draw_PicCropped, Draw_FadeScreen

//! Hexen II's menus (H2-27): uHexen2's `menu.c`, its titles sliding down from the top, its
//! items in the big font, the class and difficulty menus before a new game, and the credits
//! the quit screen scrolls.

mod credits;

use qs_vfs::MissionPack;

use super::{
    Ink, MENU_SAVEGAMES, Menu, MenuEvent, MenuFrame, MenuGame, MenuKey, MenuSettings, MenuState,
    NEW_GAME_QUESTION, SAVEGAME_COMMENT_LENGTH, SAVEGAME_SCAN_LENGTH, SaveSlot, blinking,
    character, next, notify_string, pic, previous, text_box,
};
use crate::console::KeyDest;
use crate::hud::{Anchor, CHAR_SIZE, Fraction, HudItem, LmpX, Placed};
use crate::models::Random;

/// `MAX_PLAYER_CLASS` and `PORTALS_EXTRA_CLASSES`: five classes, the last the mission
/// pack's (H2-27.5).
const CLASSES: usize = 5;
const CLASSES_WITHOUT_PACK: usize = 4;
/// `NUM_DIFFLEVELS` (H2-27.6).
const DIFFICULTIES: usize = 4;
/// `MAIN_ITEMS`, `SINGLEPLAYER_ITEMS` and `SP_PORTALS_ITEMS` (H2-27.3, H2-27.4).
const MAIN_ITEMS: usize = 5;
const SINGLEPLAYER_ITEMS: usize = 3;
const SINGLEPLAYER_PACK_ITEMS: usize = 5;
/// The single player menu's items: a new game, load, save, and the mission pack's old
/// mission and intro (H2-27.4).
const SP_NEW: usize = 0;
const SP_LOAD: usize = 1;
const SP_SAVE: usize = 2;
const SP_OLD_MISSION: usize = 3;
const SP_INTRO: usize = 4;
/// The big strings' left edge, the first's top and their spacing (H2-27.3).
const BIG_X: i32 = 72;
const BIG_TOP: i32 = 60;
const BIG_SPACING: i32 = 20;
/// The spinning cursor: its left edge, its first row's top, `menudot1` to `menudot8` at ten
/// frames a second (H2-27.3).
const DOT_X: i32 = 43;
const DOT_TOP: i32 = 54;
const DOT_RATE: f64 = 10.0;
const DOTS: [&str; 8] = [
    "gfx/menu/menudot1.lmp",
    "gfx/menu/menudot2.lmp",
    "gfx/menu/menudot3.lmp",
    "gfx/menu/menudot4.lmp",
    "gfx/menu/menudot5.lmp",
    "gfx/menu/menudot6.lmp",
    "gfx/menu/menudot7.lmp",
    "gfx/menu/menudot8.lmp",
];
/// The class menu's portrait, `gfx/cport<n>.lmp`, and its frame (H2-27.5).
const PORTRAITS: [&str; CLASSES] = [
    "gfx/cport1.lmp",
    "gfx/cport2.lmp",
    "gfx/cport3.lmp",
    "gfx/cport4.lmp",
    "gfx/cport5.lmp",
];
const PORTRAIT_X: i32 = 251;
const PORTRAIT_Y: i32 = 75;
const FRAME: &str = "gfx/menu/frame.lmp";
const FRAME_X: i32 = 242;
const FRAME_Y: i32 = 54;
/// The titles each menu slides down, and the plaque beside them (H2-27.2).
const TITLE_MAIN: &str = "gfx/menu/title0.lmp";
const TITLE_SINGLE: &str = "gfx/menu/title1.lmp";
const TITLE_CLASS: &str = "gfx/menu/title2.lmp";
const TITLE_OPTIONS: &str = "gfx/menu/title3.lmp";
const TITLE_DIFFICULTY: &str = "gfx/menu/title5.lmp";
const TITLE_KEYS: &str = "gfx/menu/title6.lmp";
const TITLE_LOAD: &str = "gfx/menu/load.lmp";
const TITLE_SAVE: &str = "gfx/menu/save.lmp";
const PLAQUE: &str = "gfx/menu/hplaque.lmp";
const PLAQUE_X: i32 = 10;
/// `NUM_HELP_PAGES`, `gfx/menu/help01.lmp` to `help05.lmp`, each over the whole screen
/// (H2-27.9).
pub const MENU_HEXEN2_HELP: [&str; 5] = [
    "gfx/menu/help01.lmp",
    "gfx/menu/help02.lmp",
    "gfx/menu/help03.lmp",
    "gfx/menu/help04.lmp",
    "gfx/menu/help05.lmp",
];
/// The big font (H2-27.1): `bigfont2.lmp`, the demo's `bigfont.lmp` without it, and the
/// widths `M_BuildBigCharWidth` measured, saved as `fontsize.lmp`.
pub const MENU_BIGFONT: &str = "gfx/menu/bigfont2.lmp";
pub const MENU_BIGFONT_OLD: &str = "gfx/menu/bigfont.lmp";
pub const MENU_BIGFONT_SIZES: &str = "gfx/menu/fontsize.lmp";
/// The big font's cells: 20 pixels square, eight to a row, of which 19 are measured;
/// 27 characters, `A` to `Z` and `/`.
const BIG_CELL: usize = 20;
const BIG_MEASURED: usize = 19;
const BIG_COLUMNS: usize = 8;
const BIG_CHARS: usize = 27;
const BIG_SLASH: u8 = 26;
/// `M_DrawBigCharacter`'s space, 32 wide, and `C` before `P`, 3 wider.
const BIG_SPACE_WIDTH: i32 = 32;
const BIG_CP_EXTRA: i8 = 3;
/// `M_BuildBigCharWidth`: an `After` row with no ink, and the gap two characters keep.
const BIG_NO_INK: i32 = 20;
const BIG_GAP: i32 = 15;
/// The line cursor's left edge and the lists' first row, 8 apart (H2-27.7, H2-27.14).
const LIST_TOP: i32 = 60;
const SLOTS_X: i32 = 16;
const SLOTS_CURSOR_X: i32 = 8;
/// `SAVEGAME_VERSION`: the version a saved game's `info.dat` must have to list (H2-27.7).
const SAVEGAME_VERSION: i64 = 5;
/// The options' rows of uHexen2's software build (H2-27.14).
const OPT_CUSTOMIZE: usize = 0;
const OPT_CONSOLE: usize = 1;
const OPT_DEFAULTS: usize = 2;
const OPT_SCRSIZE: usize = 3;
const OPT_GAMMA: usize = 4;
const OPT_MOUSESPEED: usize = 5;
const OPT_MUSICTYPE: usize = 6;
const OPT_MUSICVOL: usize = 7;
const OPT_SNDVOL: usize = 8;
const OPT_ALWAYRUN: usize = 9;
const OPT_INVMOUSE: usize = 10;
const OPT_ALWAYSMLOOK: usize = 11;
const OPT_USEMOUSE: usize = 12;
const OPT_CROSSHAIR: usize = 13;
const OPT_CHASE_ACTIVE: usize = 14;
const OPT_VIDEO: usize = 15;
const OPTIONS_ITEMS: usize = 16;
/// The options' labels' left edge, the cursor's and the values' (H2-27.14).
const OPTIONS_LABEL_X: i32 = 16;
const OPTIONS_CURSOR_X: i32 = 200;
const OPTIONS_VALUE_X: i32 = 220;
/// `SLIDER_RANGE`, and the slider's characters, `256` to `259` (H2-27.14).
const SLIDER_RANGE: i32 = 10;
const SLIDER_LEFT: u8 = 0;
const SLIDER_TRACK: u8 = 1;
const SLIDER_RIGHT: u8 = 2;
const SLIDER_KNOB: u8 = 3;
/// `scr_viewsize`'s step and the range `SCR_CalcRefdef` keeps it in (H2-27.14).
const VIEWSIZE_STEP: f32 = 10.0;
const VIEWSIZE_MIN: f32 = 30.0;
const VIEWSIZE_MAX: f32 = 130.0;
/// `v_gamma`'s, `sensitivity`'s and the volumes' steps and ranges (H2-27.14).
const GAMMA_STEP: f64 = 0.05;
const GAMMA_MIN: f32 = 0.5;
const SENSITIVITY_STEP: f64 = 0.5;
const SENSITIVITY_MIN: f32 = 1.0;
const SENSITIVITY_MAX: f32 = 11.0;
const VOLUME_STEP: f64 = 0.1;
/// `cl_forwardspeed` walking and running (H2-27.14).
const WALK_SPEED: f32 = 200.0;
const RUN_SPEED: f32 = 400.0;
/// The keys menu: the commands shown at once, the arrows' left edge and characters, the
/// prompt's row and left edges, the first binding's row, and the columns (H2-27.14).
const KEYS_SIZE: usize = 14;
const KEYS_ARROW_X: i32 = 6;
const KEYS_ARROW_UP: u8 = 128;
const KEYS_ARROW_DOWN: u8 = 129;
const KEYS_PROMPT_Y: i32 = 64;
const KEYS_GRAB_X: i32 = 12;
const KEYS_HINT_X: i32 = 18;
const KEYS_TOP: i32 = 80;
const KEYS_LABEL_X: i32 = 16;
const KEYS_BOUND_X: i32 = 140;
const KEYS_CURSOR_X: i32 = 130;
const KEYS_OR_COLUMNS: i32 = 4;
/// The quit screen's credits (H2-27.10): the lines shown, their speed in lines a second, the
/// box, the first credit's row, the text's left edge, the strips' left edge and columns, and
/// the second credits' sound and the mission pack's CD track.
const QUIT_SIZE: usize = 16;
const CREDITS_SPEED: f64 = 1.75;
const CREDITS_BOX_WIDTH: i32 = 38;
const CREDITS_BOX_LINES: i32 = 23;
const CREDITS_HEADER_Y: i32 = 12;
const CREDITS_TOP: i32 = 52;
const CREDITS_X: i32 = 24;
const CREDITS_STRIPS: i32 = 34;
const CREDITS_STEVE_AT: f32 = 55.0;
const CREDITS_STEVE: &str = "rj/steve.wav";
const CREDITS_TRACK: u8 = 12;
/// The quit screen's lines above the credits: centred on the 320 wide menu.
const MENU_CENTRE: i32 = 160;
/// `M_Menu_Main_f` and the rest: the clicks Hexen II's menus play (H2-27.3).
const SOUND_MOVE: &str = "raven/menu1.wav";
const SOUND_ENTER: &str = "raven/menu2.wav";
const SOUND_ADJUST: &str = "raven/menu3.wav";
/// The question before a saved game is deleted (H2-27.7).
const DELETE_QUESTION: &[u8] = b"Are you sure you want to\ndelete this saved game?\n";
/// The map a new game starts on, and the mission pack's intermission (H2-27.6).
const NEW_GAME_MAP: &str = "demo1";

/// `ClassNamesU`, the class menu's names (H2-27.5).
const CLASS_NAMES: [&str; CLASSES] = ["PALADIN", "CRUSADER", "NECROMANCER", "ASSASSIN", "DEMONESS"];

/// `DiffNames`: each class's names of the four skills (H2-27.6).
const DIFFICULTY_NAMES: [[&str; DIFFICULTIES]; CLASSES] = [
    ["APPRENTICE", "SQUIRE", "ADEPT", "LORD"],
    ["GALLANT", "HOLY AVENGER", "DIVINE HERO", "LEGEND"],
    ["SORCERER", "DARK SERVANT", "WARLOCK", "LICH KING"],
    ["ROGUE", "CUTTHROAT", "EXECUTIONER", "WIDOW MAKER"],
    ["LARVA", "SPAWN", "FIEND", "SHE BITCH"],
];

/// `bindnames`: the commands Hexen II's keys menu binds and their labels (H2-27.14).
pub const MENU_HEXEN2_BINDINGS: [(&str, &str); 42] = [
    ("+attack", "attack"),
    ("impulse 10", "next weapon"),
    ("impulse 12", "prev.weapon"),
    ("+jump", "jump / swim up"),
    ("+forward", "walk forward"),
    ("+back", "backpedal"),
    ("+left", "turn left"),
    ("+right", "turn right"),
    ("+speed", "run"),
    ("+moveleft", "step left"),
    ("+moveright", "step right"),
    ("+strafe", "sidestep"),
    ("+crouch", "crouch"),
    ("+lookup", "look up"),
    ("+lookdown", "look down"),
    ("centerview", "center view"),
    ("+moveup", "swim up"),
    ("+movedown", "swim down"),
    ("impulse 13", "lift object"),
    ("invuse", "use inv item"),
    ("invdrop", "drop inv item"),
    ("+showinfo", "full inventory"),
    ("+showdm", "info / frags"),
    ("toggle_dm", "toggle frags"),
    ("+infoplaque", "objectives"),
    ("invleft", "inv move left"),
    ("invright", "inv move right"),
    ("impulse 100", "inv:torch"),
    ("impulse 101", "inv:qrtz flask"),
    ("impulse 102", "inv:mystic urn"),
    ("impulse 103", "inv:krater"),
    ("impulse 104", "inv:chaos devc"),
    ("impulse 105", "inv:tome power"),
    ("impulse 106", "inv:summon stn"),
    ("impulse 107", "inv:invisiblty"),
    ("impulse 108", "inv:glyph"),
    ("impulse 109", "inv:boots"),
    ("impulse 110", "inv:repulsion"),
    ("impulse 111", "inv:bo peep"),
    ("impulse 112", "inv:flight"),
    ("impulse 113", "inv:force cube"),
    ("impulse 114", "inv:icon defn"),
];

/// The pictures Hexen II's menus draw, which the host loads (H2-27); the help pages are
/// [`MENU_HEXEN2_HELP`], loaded opaque, and the big font [`MENU_BIGFONT`].
pub const MENU_HEXEN2_PICTURES: [&str; 23] = [
    TITLE_MAIN,
    TITLE_SINGLE,
    TITLE_CLASS,
    TITLE_OPTIONS,
    TITLE_DIFFICULTY,
    TITLE_KEYS,
    TITLE_LOAD,
    TITLE_SAVE,
    PLAQUE,
    FRAME,
    "gfx/menu/menudot1.lmp",
    "gfx/menu/menudot2.lmp",
    "gfx/menu/menudot3.lmp",
    "gfx/menu/menudot4.lmp",
    "gfx/menu/menudot5.lmp",
    "gfx/menu/menudot6.lmp",
    "gfx/menu/menudot7.lmp",
    "gfx/menu/menudot8.lmp",
    "gfx/cport1.lmp",
    "gfx/cport2.lmp",
    "gfx/cport3.lmp",
    "gfx/cport4.lmp",
    "gfx/cport5.lmp",
];

/// `bgmtype` and `bgm_extmusic` as the options show them (H2-27.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MusicType {
    /// `bgmtype` `cd`.
    #[default]
    Cd,
    /// `bgmtype` `midi` with `bgm_extmusic` 0: "MIDI ONLY".
    MidiOnly,
    /// `bgmtype` `midi` with `bgm_extmusic` on: "ALL CODECS".
    AllCodecs,
    /// Any other `bgmtype`: "None".
    None,
}

impl MusicType {
    /// The type of `bgmtype`, compared without case as `M_Options_Draw` compares it, and
    /// `bgm_extmusic`, read as `bgm_extmusic.integer`, toward zero.
    #[must_use]
    pub fn read(bgmtype: &str, extmusic: f32) -> Self {
        if bgmtype.eq_ignore_ascii_case("midi") {
            if extmusic.trunc() == 0.0 {
                Self::MidiOnly
            } else {
                Self::AllCodecs
            }
        } else if bgmtype.eq_ignore_ascii_case("cd") {
            Self::Cd
        } else {
            Self::None
        }
    }

    /// `M_Options_Draw`'s words for it.
    const fn words(self) -> &'static [u8] {
        match self {
            Self::Cd => b"CD",
            Self::MidiOnly => b"MIDI ONLY",
            Self::AllCodecs => b"ALL CODECS",
            Self::None => b"None",
        }
    }

    /// `M_AdjustSliders`' `OPT_MUSICTYPE` (H2-27.14): the lines that set `bgmtype` and
    /// `bgm_extmusic` to the type `dir` steps to, in `menu.c`'s order.
    fn step(self, dir: i32, events: &mut Vec<MenuEvent>) {
        let mut run = |line: &str| events.push(MenuEvent::Run(line.to_owned()));
        match (self, dir < 0) {
            (Self::AllCodecs, true) => run("bgm_extmusic 0"),
            (Self::AllCodecs, false) => run("bgmtype cd"),
            (Self::MidiOnly, true) => run("bgmtype none"),
            (Self::MidiOnly, false) => run("bgm_extmusic 1"),
            (Self::Cd, true) => {
                run("bgmtype midi");
                run("bgm_extmusic 1");
            }
            (Self::Cd, false) => run("bgmtype none"),
            (Self::None, true) => run("bgmtype cd"),
            (Self::None, false) => {
                run("bgm_extmusic 0");
                run("bgmtype midi");
            }
        }
    }
}

/// Whether mouse look is held, `in_mlook.state & 1`, which Hexen II's options show and a
/// configuration keeps as `+mlook` (INPUT-4.1, H2-27.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseLook {
    /// It is held.
    Held,
    /// It is not.
    #[default]
    Released,
}

/// The settings Hexen II's options show beyond Quake's (H2-27.14).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hexen2Settings {
    /// `bgmtype` and `bgm_extmusic`.
    pub music: MusicType,
    /// `bgmtype`'s text, which leaving the main menu compares with `strcmp` (H2-27.3).
    pub bgmtype: String,
    /// `in_mlook.state & 1`: whether mouse look is held.
    pub mlook: MouseLook,
    /// `_enable_mouse`.
    pub enable_mouse: f32,
    /// `crosshair`.
    pub crosshair: f32,
    /// `chase_active`.
    pub chase_active: f32,
    /// `_cl_playerclass`, which names the difficulty menu's skills.
    pub playerclass: f32,
}

impl Hexen2Settings {
    /// The settings, each read by its name from `setting` or `text`, with `mlook` not held.
    #[must_use]
    pub fn read(setting: &dyn Fn(&str) -> f32, text: &dyn Fn(&str) -> Option<String>) -> Self {
        let bgmtype = text("bgmtype").unwrap_or_default();
        Self {
            music: MusicType::read(&bgmtype, setting("bgm_extmusic")),
            bgmtype,
            mlook: MouseLook::Released,
            enable_mouse: setting("_enable_mouse"),
            crosshair: setting("crosshair"),
            chase_active: setting("chase_active"),
            playerclass: setting("_cl_playerclass"),
        }
    }
}

/// The big font's widths, `BigCharWidth` (H2-27.1): how far each character moves the next
/// one on, by the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BigFont {
    widths: [[i8; BIG_CHARS]; BIG_CHARS],
}

impl Default for BigFont {
    fn default() -> Self {
        Self {
            widths: [[0; BIG_CHARS]; BIG_CHARS],
        }
    }
}

impl BigFont {
    /// `M_Init`'s widths from `fontsize.lmp`, `None` when the file is not `27 * 27` bytes,
    /// "Unexpected file size", which `M_BuildBigCharWidth` then measures.
    #[must_use]
    pub fn from_sizes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != BIG_CHARS.saturating_mul(BIG_CHARS) {
            return None;
        }
        let mut font = Self::default();
        for (row, chunk) in font.widths.iter_mut().zip(bytes.chunks(BIG_CHARS)) {
            for (width, &byte) in row.iter_mut().zip(chunk) {
                // The file's `char`s, signed on the x86 the game shipped for.
                *width = i8::from_ne_bytes([byte]);
            }
        }
        Some(font)
    }

    /// `M_BuildBigCharWidth` (H2-27.1): each pair's width measured from the font's pixels,
    /// `width` a row, 0 for no ink: the first's widest ink plus one, less how far the second
    /// may come in before a row of the two is closer than 15 pixels.
    #[must_use]
    pub fn measure(width: usize, pixels: &[u8]) -> Self {
        let ink = |n: usize, x: usize, y: usize| -> bool {
            let cell_row = n.checked_div(BIG_COLUMNS).unwrap_or(0);
            let cell_column = n.checked_rem(BIG_COLUMNS).unwrap_or(0);
            let row = cell_row.saturating_mul(BIG_CELL).saturating_add(y);
            let column = cell_column.saturating_mul(BIG_CELL).saturating_add(x);
            row.checked_mul(width)
                .and_then(|start| start.checked_add(column))
                .and_then(|at| pixels.get(at))
                .is_some_and(|&p| p != 0)
        };
        let mut font = Self::default();
        for (a, row) in font.widths.iter_mut().enumerate() {
            let mut after = [BIG_NO_INK; BIG_MEASURED];
            let mut biggest = 0_i32;
            for (y, last) in after.iter_mut().enumerate() {
                for x in 0..BIG_MEASURED {
                    if ink(a, x, y) {
                        let x = i32::try_from(x).unwrap_or(0);
                        *last = x;
                        biggest = biggest.max(x);
                    }
                }
            }
            let biggest = biggest.saturating_add(1);
            for (b, width) in row.iter_mut().enumerate() {
                let mut before = [0_i32; BIG_MEASURED];
                for (y, blank) in before.iter_mut().enumerate() {
                    *blank =
                        i32::try_from((0..BIG_MEASURED).take_while(|&x| !ink(b, x, y)).count())
                            .unwrap_or(0);
                }
                let mut adjustment = 0_i32;
                'closer: loop {
                    for (&last, blank) in after.iter().zip(before.iter_mut()) {
                        if last.saturating_sub(*blank) >= BIG_GAP {
                            break 'closer;
                        }
                        *blank = blank.saturating_sub(1);
                    }
                    adjustment = adjustment.saturating_sub(1);
                }
                // `BigCharWidth[numA][numB] = adjustment + biggestX;`, a `char`.
                *width = i8::try_from(adjustment.saturating_add(biggest)).unwrap_or(0);
            }
        }
        font
    }

    /// `M_DrawBigCharacter (x, y, num, numNext)`: `num` drawn at `x`, `y` and how far the
    /// next character moves on: 32 for a space, which is not drawn; 0 for a character not
    /// `A` to `Z` or `/`, or before one; else the pair's width, 3 more for `C` before `P`.
    fn character(&self, out: &mut Vec<Placed>, (x, y): (i32, i32), num: u8, next: u8) -> i32 {
        if num == b' ' {
            return BIG_SPACE_WIDTH;
        }
        let Some(cell) = big_cell(num) else {
            return 0;
        };
        out.push(Placed {
            anchor: Anchor::Centered,
            item: HudItem::BigChar { x, y, cell },
        });
        let Some(after) = big_cell(next) else {
            return 0;
        };
        let extra = if (num, next) == (b'C', b'P') {
            BIG_CP_EXTRA
        } else {
            0
        };
        let width = self
            .widths
            .get(usize::from(cell))
            .and_then(|row| row.get(usize::from(after)))
            .copied()
            .unwrap_or(0);
        i32::from(width.saturating_add(extra))
    }

    /// `M_DrawBigString`: `text` from `x`, `y`, each character moved on by the last.
    fn string(&self, out: &mut Vec<Placed>, x: i32, y: i32, text: &str) {
        let bytes = text.as_bytes();
        let mut x = x;
        for (i, &c) in bytes.iter().enumerate() {
            let next = bytes.get(i.saturating_add(1)).copied().unwrap_or(0);
            x = x.saturating_add(self.character(out, (x, y), c, next));
        }
    }
}

/// The big font's cell of `c`: `A` to `Z` 0 to 25, `/` 26, else none.
fn big_cell(c: u8) -> Option<u8> {
    match c {
        b'/' => Some(BIG_SLASH),
        b'A'..=b'Z' => Some(c.saturating_sub(b'A')),
        _ => None,
    }
}

/// `ScrollTitle`'s state (H2-27.2): how far the title and the plaque are down, where each is
/// going, the title shown and whether it may change.
#[derive(Clone, Debug, PartialEq)]
struct Titles {
    /// `TitlePercent` and `TitleTargetPercent`.
    title: f32,
    title_target: f32,
    /// `LogoPercent` and `LogoTargetPercent`.
    logo: f32,
    logo_target: f32,
    /// `LastName`.
    shown: &'static str,
    /// `CanSwitch`.
    can_switch: bool,
}

impl Default for Titles {
    fn default() -> Self {
        Self {
            title: 0.0,
            title_target: 1.0,
            logo: 0.0,
            logo_target: 1.0,
            shown: "",
            can_switch: true,
        }
    }
}

/// `ScrollTitle`'s speeds: the title down in half a second, up in 0.15, and the plaque down
/// in 0.15, each at least its least step a frame.
const TITLE_DOWN: f64 = 0.5;
const TITLE_DOWN_LEAST: f64 = 0.004;
const TITLE_UP: f64 = 0.15;
const TITLE_UP_LEAST: f64 = 0.02;
const LOGO_DOWN: f64 = 0.15;
const LOGO_DOWN_LEAST: f64 = 0.02;

impl Titles {
    /// `M_ToggleMenu_f`'s "`LogoTargetPercent = TitleTargetPercent = 1; LogoPercent =
    /// TitlePercent = 0;`": both slide in again.
    fn restart(&mut self) {
        self.title_target = 1.0;
        self.logo_target = 1.0;
        self.title = 0.0;
        self.logo = 0.0;
    }

    /// `ScrollTitle (name)` after `frametime` (H2-27.2): the title shown slides up before
    /// another comes down, and the plaque slides down once; the two drawn into `out`, the
    /// plaque but in the keys menu.
    fn scroll(
        &mut self,
        out: &mut Vec<Placed>,
        name: &'static str,
        frametime: Option<f64>,
        state: MenuState,
    ) {
        if let Some(frametime) = frametime {
            let title = f64::from(self.title);
            let target = f64::from(self.title_target);
            if title < target {
                let delta = ((target - title) / TITLE_DOWN * frametime).max(TITLE_DOWN_LEAST);
                self.title = f32_of(title + delta).min(self.title_target);
            } else if title > target {
                let delta = ((title - target) / TITLE_UP * frametime).max(TITLE_UP_LEAST);
                self.title = f32_of(title - delta);
                if self.title <= self.title_target {
                    self.title = self.title_target;
                    self.can_switch = true;
                }
            }
            let logo = f64::from(self.logo);
            let logo_target = f64::from(self.logo_target);
            if logo < logo_target {
                let delta = ((logo_target - logo) / LOGO_DOWN * frametime).max(LOGO_DOWN_LEAST);
                self.logo = f32_of(logo + delta).min(self.logo_target);
            }
            // `TitleTargetPercent != 0`.
            let leaving = self.title_target != 0.0;
            if !self.shown.eq_ignore_ascii_case(name) && leaving {
                self.title_target = 0.0;
            }
            if self.can_switch {
                self.shown = name;
                self.can_switch = false;
                self.title_target = 1.0;
            }
        }
        out.push(Placed {
            anchor: Anchor::Centered,
            item: HudItem::Lowered {
                path: self.shown.to_owned(),
                x: LmpX::Centred,
                down: Fraction::new(self.title),
            },
        });
        if state != MenuState::Keys {
            out.push(Placed {
                anchor: Anchor::Centered,
                item: HudItem::Lowered {
                    path: PLAQUE.to_owned(),
                    x: LmpX::At(PLAQUE_X),
                    down: Fraction::new(self.logo),
                },
            });
        }
    }
}

/// A C `double` stored in a `float`.
fn f32_of(value: f64) -> f32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec H2-27.2: the double sum stored back in the float"
    )]
    let value = value as f32;
    value
}

/// Which game a new game from the single player menu starts (H2-27.4): `m_enter_portals`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mission {
    /// The game's own, or the mission pack's old mission: `map demo1`.
    #[default]
    Old,
    /// The mission pack's new one: intermission 12, then `keep1`.
    New,
}

/// What the class menu does after a class is chosen, `class_flag` (H2-27.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AfterClass {
    /// `M_Menu_Class_f`'s: the difficulty menu.
    #[default]
    Difficulty,
    /// `menu_class`'s, `M_Menu_Class2_f`: the menu closes.
    Close,
}

/// Which credits the quit screen scrolls (H2-27.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Credits {
    /// `CreditText` or `CreditTextMP`.
    #[default]
    First,
    /// `Credit2Text` or `Credit2TextMP`, from the third scroll.
    Second,
}

/// The quit screen's scroll (H2-27.10): `LinePos`, `LineTimes`, the credits and
/// `SoundPlayed`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Scroll {
    line: f32,
    times: u32,
    credits: Credits,
    steve: bool,
}

/// Whose menus a [`Menu`] draws: Quake's, or Hexen II's with the mission pack or not (H2-27).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MenuLook {
    /// Quake's.
    #[default]
    Quake,
    /// Hexen II's.
    Hexen2(MissionPack),
}

/// Hexen II's menus' own state (H2-27).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Hexen2Menu {
    /// Whose menus they are, and for Hexen II's `gameflags & GAME_PORTALS`.
    look: MenuLook,
    font: BigFont,
    titles: Titles,
    class_cursor: usize,
    after_class: AfterClass,
    difficulty_cursor: usize,
    mission: Mission,
    /// `keys_top`: the first command the keys menu shows.
    keys_top: usize,
    /// `old_bgmtype`: the music type the options opened on, empty once the main menu closed.
    old_music: Option<String>,
    scroll: Scroll,
}

impl Hexen2Menu {
    /// Hexen II's menus, with the mission pack or not, and the big font's widths.
    pub(super) fn new(mission_pack: MissionPack, font: BigFont) -> Self {
        Self {
            look: MenuLook::Hexen2(mission_pack),
            font,
            ..Self::default()
        }
    }

    /// Whether the mission pack is played.
    fn portals(&self) -> bool {
        match self.look {
            MenuLook::Hexen2(MissionPack::Present) => true,
            MenuLook::Hexen2(MissionPack::Absent) | MenuLook::Quake => false,
        }
    }

    /// The classes the class menu offers (H2-27.5): the demoness only for the mission
    /// pack's new mission, `DISALLOW_DEMONESS_IN_OLD_GAME`.
    fn classes(&self) -> usize {
        if self.portals() && self.mission == Mission::New {
            CLASSES
        } else {
            CLASSES_WITHOUT_PACK
        }
    }

    /// The single player menu's items (H2-27.4).
    fn singleplayer_items(&self) -> usize {
        if self.portals() {
            SINGLEPLAYER_PACK_ITEMS
        } else {
            SINGLEPLAYER_ITEMS
        }
    }

    /// `M_Difficulty_Draw`'s `setup_class` (H2-27.6): `_cl_playerclass` from 1, the last
    /// class outside 1 to 5, the game's last without the mission pack, from 0.
    fn setup_class(&self, playerclass: f32) -> usize {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "spec H2-27.6: `cl_playerclass.integer`, the float toward zero"
        )]
        let class = playerclass as i32;
        let class = usize::try_from(class)
            .ok()
            .filter(|class| (1..=CLASSES).contains(class))
            .unwrap_or(CLASSES);
        let class = if class > CLASSES_WITHOUT_PACK && !self.portals() {
            CLASSES_WITHOUT_PACK
        } else {
            class
        };
        class.saturating_sub(1)
    }

    /// The credits the quit screen scrolls now, and how many lines they have.
    fn credits(&self) -> &'static [&'static str] {
        match (self.portals(), self.scroll.credits) {
            (false, Credits::First) => &credits::CREDITS,
            (false, Credits::Second) => &credits::CREDITS_2,
            (true, Credits::First) => &credits::CREDITS_MP,
            (true, Credits::Second) => &credits::CREDITS_2_MP,
        }
    }
}

impl Menu {
    /// Hexen II's menus (H2-27), for a game with the mission pack or not, with the big
    /// font's widths.
    #[must_use]
    pub fn hexen2(mission_pack: MissionPack, font: BigFont) -> Self {
        Self {
            hexen2: Hexen2Menu::new(mission_pack, font),
            ..Self::default()
        }
    }

    /// Whose menus these are.
    pub(super) const fn look(&self) -> MenuLook {
        self.hexen2.look
    }

    /// `M_ToggleMenu_f`'s titles slid in again as the main menu opens (H2-27.2).
    pub(super) fn restart_titles(&mut self) {
        self.hexen2.titles.restart();
    }

    /// `M_Menu_Quit_f`'s scroll from its start (H2-27.10).
    pub(super) fn restart_credits(&mut self) {
        self.hexen2.scroll = Scroll::default();
    }

    /// `M_Menu_Options_f`'s "`if (old_bgmtype[0] == 0)`": the music type the options open on.
    pub(super) fn note_music(&mut self, settings: &MenuSettings) {
        if self.hexen2.old_music.is_none() {
            self.hexen2.old_music = Some(settings.hexen2.bgmtype.clone());
        }
    }

    /// `M_Menu_Class2_f`, the `menu_class` command (H2-27.5): the class menu, closing once a
    /// class is chosen.
    pub fn class(&mut self) -> KeyDest {
        self.hexen2.after_class = AfterClass::Close;
        self.state = MenuState::Class;
        KeyDest::Menu
    }

    /// `M_Keydown` in Hexen II's menus (H2-27.3 to H2-27.10).
    pub(super) fn hexen2_key(
        &mut self,
        key: MenuKey,
        game: &MenuGame<'_>,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        match self.state {
            MenuState::None => KeyDest::Game,
            MenuState::Main => self.hexen2_main_key(key, game, events),
            MenuState::SinglePlayer => self.hexen2_singleplayer_key(key, game, events),
            MenuState::NewGame => self.hexen2_new_game_key(key, game, events),
            MenuState::Class => self.class_key(key, events),
            MenuState::Difficulty => self.difficulty_key(key, events),
            MenuState::Load | MenuState::Save => self.hexen2_slot_key(key, events),
            MenuState::DeleteSave => self.delete_save_key(key, events),
            MenuState::Options => self.hexen2_options_key(key, &game.settings, events),
            MenuState::Keys => self.hexen2_keys_key(key, game, events),
            MenuState::Help => self.hexen2_help_key(key),
            MenuState::Quit => self.quit_key(key, events),
        }
    }

    /// One step of `cursor` among `items` for the up and down arrows, with the click.
    fn moved(cursor: &mut usize, items: usize, key: MenuKey, events: &mut Vec<MenuEvent>) {
        events.push(MenuEvent::Sound(SOUND_MOVE));
        *cursor = if matches!(key, MenuKey::Up | MenuKey::Left) {
            previous(*cursor, items)
        } else {
            next(*cursor, items)
        };
    }

    /// `M_Main_Key` (H2-27.3): Escape closes the menus, restarting the music when the options
    /// changed its type.
    fn hexen2_main_key(
        &mut self,
        key: MenuKey,
        game: &MenuGame<'_>,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        match key {
            MenuKey::Escape => {
                // "`if (old_bgmtype[0] != 0 && strcmp(old_bgmtype,bgmtype.string) != 0)
                // BGM_RestartMusic ();`"
                if self
                    .hexen2
                    .old_music
                    .take()
                    .is_some_and(|old| old != game.settings.hexen2.bgmtype)
                {
                    events.push(MenuEvent::RestartMusic);
                }
                self.state = MenuState::None;
                KeyDest::Game
            }
            MenuKey::Up | MenuKey::Down => {
                Self::moved(&mut self.main_cursor, MAIN_ITEMS, key, events);
                KeyDest::Menu
            }
            MenuKey::Enter => {
                self.enter_sound = true;
                match self.main_cursor {
                    0 => self.hexen2_single_player(events),
                    2 => {
                        self.note_music(&game.settings);
                        self.open(MenuState::Options)
                    }
                    3 => self.help(),
                    4 => self.quit(KeyDest::Menu, game.random),
                    // H2-27.3: multiplayer is not this host's, as MENU-2.4.
                    _ => KeyDest::Menu,
                }
            }
            MenuKey::Left | MenuKey::Right | MenuKey::Delete | MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// `M_Menu_SinglePlayer_f` in Hexen II (H2-27.4): the menu, and `timelimit` set to 0.
    pub(super) fn hexen2_single_player(&mut self, events: &mut Vec<MenuEvent>) -> KeyDest {
        events.push(MenuEvent::Set {
            name: "timelimit",
            value: 0.0,
        });
        self.open(MenuState::SinglePlayer)
    }

    /// `M_SinglePlayer_Key` (H2-27.4).
    fn hexen2_singleplayer_key(
        &mut self,
        key: MenuKey,
        game: &MenuGame<'_>,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        let items = self.hexen2.singleplayer_items();
        match key {
            MenuKey::Escape => self.open(MenuState::Main),
            MenuKey::Up | MenuKey::Down => {
                Self::moved(&mut self.singleplayer_cursor, items, key, events);
                KeyDest::Menu
            }
            MenuKey::Enter => {
                self.enter_sound = true;
                self.hexen2.mission = Mission::Old;
                match self.singleplayer_cursor {
                    SP_NEW | SP_OLD_MISSION => {
                        if self.singleplayer_cursor == SP_NEW && self.hexen2.portals() {
                            self.hexen2.mission = Mission::New;
                        }
                        if game.server_active {
                            self.state = MenuState::NewGame;
                            KeyDest::Menu
                        } else {
                            self.hexen2_new_game(game, events)
                        }
                    }
                    SP_LOAD => self.load(game),
                    SP_SAVE => self.save(KeyDest::Menu, game),
                    SP_INTRO if self.hexen2.portals() => {
                        events.push(MenuEvent::Run("playdemo t9".to_owned()));
                        KeyDest::Game
                    }
                    _ => KeyDest::Menu,
                }
            }
            MenuKey::Left | MenuKey::Right | MenuKey::Delete | MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// `SCR_ModalMessage`'s answer before a new game (H2-27.4): `y` starts it, `n` or
    /// Escape stay in the single player menu.
    fn hexen2_new_game_key(
        &mut self,
        key: MenuKey,
        game: &MenuGame<'_>,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        match key {
            MenuKey::Char(b'y' | b'Y') => self.hexen2_new_game(game, events),
            MenuKey::Escape | MenuKey::Char(b'n' | b'N') => {
                self.state = MenuState::SinglePlayer;
                KeyDest::Menu
            }
            MenuKey::Up
            | MenuKey::Down
            | MenuKey::Left
            | MenuKey::Right
            | MenuKey::Enter
            | MenuKey::Delete
            | MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// A new game (H2-27.4): the game running disconnected, one player in single player,
    /// and the class menu.
    fn hexen2_new_game(&mut self, game: &MenuGame<'_>, events: &mut Vec<MenuEvent>) -> KeyDest {
        if game.server_active {
            events.push(MenuEvent::Run("disconnect".to_owned()));
        }
        for line in ["maxplayers 1", "coop 0", "deathmatch 0"] {
            events.push(MenuEvent::Run(line.to_owned()));
        }
        self.hexen2.after_class = AfterClass::Difficulty;
        self.state = MenuState::Class;
        KeyDest::Menu
    }

    /// `M_Class_Key` (H2-27.5): Enter chooses the class, then the difficulty or the game;
    /// Escape goes back; the arrows left and right do nothing, and any other key closes the
    /// menus.
    fn class_key(&mut self, key: MenuKey, events: &mut Vec<MenuEvent>) -> KeyDest {
        let classes = self.hexen2.classes();
        match key {
            MenuKey::Left | MenuKey::Right => KeyDest::Menu,
            MenuKey::Escape => self.hexen2_single_player(events),
            MenuKey::Up | MenuKey::Down => {
                Self::moved(&mut self.hexen2.class_cursor, classes, key, events);
                KeyDest::Menu
            }
            MenuKey::Enter => {
                let class = self.hexen2.class_cursor.saturating_add(1);
                events.push(MenuEvent::Run(format!("playerclass {class}")));
                self.enter_sound = true;
                match self.hexen2.after_class {
                    AfterClass::Difficulty => {
                        self.state = MenuState::Difficulty;
                        KeyDest::Menu
                    }
                    AfterClass::Close => {
                        self.state = MenuState::None;
                        KeyDest::Game
                    }
                }
            }
            MenuKey::Delete | MenuKey::Char(_) => {
                self.state = MenuState::None;
                KeyDest::Game
            }
        }
    }

    /// `M_Difficulty_Key` (H2-27.6): Enter sets `skill` and starts the game, the mission
    /// pack's new mission with its intermission; Escape goes back to the classes.
    fn difficulty_key(&mut self, key: MenuKey, events: &mut Vec<MenuEvent>) -> KeyDest {
        match key {
            MenuKey::Left | MenuKey::Right => KeyDest::Menu,
            MenuKey::Escape => {
                self.hexen2.after_class = AfterClass::Difficulty;
                self.state = MenuState::Class;
                KeyDest::Menu
            }
            MenuKey::Up | MenuKey::Down => {
                Self::moved(
                    &mut self.hexen2.difficulty_cursor,
                    DIFFICULTIES,
                    key,
                    events,
                );
                KeyDest::Menu
            }
            MenuKey::Enter => {
                let skill = u8::try_from(self.hexen2.difficulty_cursor).unwrap_or(0);
                events.push(MenuEvent::Set {
                    name: "skill",
                    value: f32::from(skill),
                });
                self.enter_sound = true;
                self.state = MenuState::None;
                match self.hexen2.mission {
                    Mission::New => events.push(MenuEvent::MissionPackStart),
                    Mission::Old => {
                        events.push(MenuEvent::Run("wait".to_owned()));
                        events.push(MenuEvent::Run(format!("map {NEW_GAME_MAP}")));
                    }
                }
                KeyDest::Game
            }
            MenuKey::Delete | MenuKey::Char(_) => {
                self.state = MenuState::None;
                KeyDest::Game
            }
        }
    }

    /// `M_Load_Key` and `M_Save_Key` (H2-27.7): Delete asks before a saved game is deleted.
    fn hexen2_slot_key(&mut self, key: MenuKey, events: &mut Vec<MenuEvent>) -> KeyDest {
        match key {
            MenuKey::Escape => self.hexen2_single_player(events),
            MenuKey::Up | MenuKey::Left | MenuKey::Down | MenuKey::Right => {
                Self::moved(&mut self.load_cursor, MENU_SAVEGAMES, key, events);
                KeyDest::Menu
            }
            MenuKey::Delete => {
                events.push(MenuEvent::Sound(SOUND_ENTER));
                if matches!(self.slots.get(self.load_cursor), Some(Some(_))) {
                    self.delete_from = self.state;
                    self.state = MenuState::DeleteSave;
                }
                KeyDest::Menu
            }
            MenuKey::Enter if self.state == MenuState::Load => {
                events.push(MenuEvent::Sound(SOUND_ENTER));
                if !matches!(self.slots.get(self.load_cursor), Some(Some(_))) {
                    return KeyDest::Menu;
                }
                self.state = MenuState::None;
                events.push(MenuEvent::Run(format!("load s{}", self.load_cursor)));
                KeyDest::Game
            }
            MenuKey::Enter => {
                self.state = MenuState::None;
                events.push(MenuEvent::Run(format!("save s{}", self.load_cursor)));
                KeyDest::Game
            }
            MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// `SCR_ModalMessage`'s answer before a saved game is deleted (H2-27.7): `y` deletes it,
    /// for the host to scan the slots again; `n` or Escape keep it.
    fn delete_save_key(&mut self, key: MenuKey, events: &mut Vec<MenuEvent>) -> KeyDest {
        match key {
            MenuKey::Char(b'y' | b'Y') => {
                events.push(MenuEvent::DeleteSave(SaveSlot::new(self.load_cursor)));
                self.state = self.delete_from;
                KeyDest::Menu
            }
            MenuKey::Escape | MenuKey::Char(b'n' | b'N') => {
                self.state = self.delete_from;
                KeyDest::Menu
            }
            MenuKey::Up
            | MenuKey::Down
            | MenuKey::Left
            | MenuKey::Right
            | MenuKey::Enter
            | MenuKey::Delete
            | MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// `M_Options_Key` (H2-27.14): as Quake's, over Hexen II's rows, the video row skipped.
    fn hexen2_options_key(
        &mut self,
        key: MenuKey,
        settings: &MenuSettings,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        let dest = match key {
            MenuKey::Escape => return self.open(MenuState::Main),
            MenuKey::Enter => {
                self.enter_sound = true;
                return match self.options_cursor {
                    OPT_CUSTOMIZE => self.open(MenuState::Keys),
                    OPT_CONSOLE => {
                        self.state = MenuState::None;
                        KeyDest::Console
                    }
                    OPT_DEFAULTS => {
                        events.push(MenuEvent::Run("exec default.cfg".to_owned()));
                        KeyDest::Menu
                    }
                    _ => {
                        settings.hexen2_adjust(self.options_cursor, 1, events);
                        KeyDest::Menu
                    }
                };
            }
            MenuKey::Up | MenuKey::Down => {
                Self::moved(&mut self.options_cursor, OPTIONS_ITEMS, key, events);
                KeyDest::Menu
            }
            MenuKey::Left => {
                settings.hexen2_adjust(self.options_cursor, -1, events);
                KeyDest::Menu
            }
            MenuKey::Right => {
                settings.hexen2_adjust(self.options_cursor, 1, events);
                KeyDest::Menu
            }
            MenuKey::Delete | MenuKey::Char(_) => KeyDest::Menu,
        };
        // "if (options_cursor == OPT_VIDEO && vid_menudrawfn == NULL)": no video menu.
        if self.options_cursor == OPT_VIDEO {
            self.options_cursor = if key == MenuKey::Up {
                OPT_VIDEO.saturating_sub(1)
            } else {
                0
            };
        }
        dest
    }

    /// `M_Keys_Key` (H2-27.14): as Quake's over Hexen II's commands, the list scrolled to keep
    /// the cursor among the 14 shown.
    fn hexen2_keys_key(
        &mut self,
        key: MenuKey,
        game: &MenuGame<'_>,
        events: &mut Vec<MenuEvent>,
    ) -> KeyDest {
        let command = MENU_HEXEN2_BINDINGS.get(self.keys_cursor).map(|(c, _)| *c);
        match key {
            MenuKey::Escape => {
                self.note_music(&game.settings);
                return self.open(MenuState::Options);
            }
            MenuKey::Left | MenuKey::Up | MenuKey::Down | MenuKey::Right => {
                Self::moved(
                    &mut self.keys_cursor,
                    MENU_HEXEN2_BINDINGS.len(),
                    key,
                    events,
                );
            }
            MenuKey::Enter => {
                events.push(MenuEvent::Sound(SOUND_ENTER));
                if let Some(command) = command
                    && (game.keys_bound)(command) == 2
                {
                    events.push(MenuEvent::Unbind(command));
                }
                self.grab = true;
            }
            MenuKey::Delete => {
                events.push(MenuEvent::Sound(SOUND_ENTER));
                if let Some(command) = command {
                    events.push(MenuEvent::Unbind(command));
                }
            }
            MenuKey::Char(_) => {}
        }
        if self.keys_cursor < self.hexen2.keys_top {
            self.hexen2.keys_top = self.keys_cursor;
        } else if self.keys_cursor >= self.hexen2.keys_top.saturating_add(KEYS_SIZE) {
            self.hexen2.keys_top = self.keys_cursor.saturating_add(1).saturating_sub(KEYS_SIZE);
        }
        KeyDest::Menu
    }

    /// `M_Help_Key` (H2-27.9): five pages.
    fn hexen2_help_key(&mut self, key: MenuKey) -> KeyDest {
        let pages = MENU_HEXEN2_HELP.len();
        match key {
            MenuKey::Escape => self.open(MenuState::Main),
            MenuKey::Up | MenuKey::Right => {
                self.enter_sound = true;
                self.help_page = next(self.help_page, pages);
                KeyDest::Menu
            }
            MenuKey::Down | MenuKey::Left => {
                self.enter_sound = true;
                self.help_page = previous(self.help_page, pages);
                KeyDest::Menu
            }
            MenuKey::Enter | MenuKey::Delete | MenuKey::Char(_) => KeyDest::Menu,
        }
    }

    /// `M_Keybind`'s click: Hexen II's (H2-27.14) or Quake's (MENU-8.3).
    pub(super) fn click_sound(&self) -> &'static str {
        match self.look() {
            MenuLook::Hexen2(_) => SOUND_MOVE,
            MenuLook::Quake => "misc/menu1.wav",
        }
    }

    /// The commands the keys menu binds: Hexen II's or Quake's.
    #[must_use]
    pub fn bindings(&self) -> &'static [(&'static str, &'static str)] {
        match self.look() {
            MenuLook::Hexen2(_) => &MENU_HEXEN2_BINDINGS,
            MenuLook::Quake => &super::MENU_BINDINGS,
        }
    }

    /// `M_Draw`'s menus in Hexen II (H2-27.2 to H2-27.10), and what they ask of the host.
    pub(super) fn hexen2_draw_state(
        &mut self,
        state: MenuState,
        frame: &MenuFrame,
        out: &mut Vec<Placed>,
        events: &mut Vec<MenuEvent>,
    ) {
        let frametime = frame.frametime;
        match state {
            MenuState::None => {}
            MenuState::Main => {
                self.hexen2.titles.scroll(out, TITLE_MAIN, frametime, state);
                let items = ["SINGLE PLAYER", "MULTIPLAYER", "OPTIONS", "HELP", "QUIT"];
                self.big_items(out, &items);
                big_cursor(out, self.main_cursor, frame.realtime);
            }
            MenuState::SinglePlayer => {
                self.hexen2
                    .titles
                    .scroll(out, TITLE_SINGLE, frametime, state);
                let mut items = vec![if self.hexen2.portals() {
                    "NEW MISSION"
                } else {
                    "NEW GAME"
                }];
                items.extend(["LOAD", "SAVE"]);
                if self.hexen2.portals() {
                    items.extend(["OLD MISSION", "VIEW INTRO"]);
                }
                self.big_items(out, &items);
                big_cursor(out, self.singleplayer_cursor, frame.realtime);
            }
            MenuState::NewGame => notify_string(out, NEW_GAME_QUESTION),
            MenuState::DeleteSave => notify_string(out, DELETE_QUESTION),
            MenuState::Class => {
                let classes = self.hexen2.classes();
                if self.hexen2.class_cursor >= classes {
                    self.hexen2.class_cursor = 0;
                }
                self.hexen2
                    .titles
                    .scroll(out, TITLE_CLASS, frametime, state);
                let names = CLASS_NAMES.get(..classes).unwrap_or_default();
                self.big_items(out, names);
                big_cursor(out, self.hexen2.class_cursor, frame.realtime);
                if let Some(portrait) = PORTRAITS.get(self.hexen2.class_cursor) {
                    pic(out, portrait, LmpX::At(PORTRAIT_X), PORTRAIT_Y);
                }
                pic(out, FRAME, LmpX::At(FRAME_X), FRAME_Y);
            }
            MenuState::Difficulty => {
                self.hexen2
                    .titles
                    .scroll(out, TITLE_DIFFICULTY, frametime, state);
                let names = DIFFICULTY_NAMES
                    .get(self.hexen2.setup_class(frame.settings.hexen2.playerclass))
                    .copied()
                    .unwrap_or_default();
                self.big_items(out, &names);
                big_cursor(out, self.hexen2.difficulty_cursor, frame.realtime);
            }
            MenuState::Load | MenuState::Save => {
                let title = if state == MenuState::Load {
                    TITLE_LOAD
                } else {
                    TITLE_SAVE
                };
                self.hexen2.titles.scroll(out, title, frametime, state);
                let mut y = LIST_TOP;
                for n in 0..MENU_SAVEGAMES {
                    let name = match self.slots.get(n) {
                        Some(Some(name)) => name.as_slice(),
                        _ => b"--- UNUSED SLOT ---",
                    };
                    Ink::High.print(out, SLOTS_X, y, name);
                    y = y.saturating_add(CHAR_SIZE);
                }
                character(
                    out,
                    SLOTS_CURSOR_X,
                    list_y(self.load_cursor),
                    blinking(frame.realtime),
                );
            }
            MenuState::Options => {
                self.hexen2
                    .titles
                    .scroll(out, TITLE_OPTIONS, frametime, state);
                frame
                    .settings
                    .draw_hexen2_options(out, self.options_cursor, frame.realtime);
            }
            MenuState::Keys => {
                self.hexen2.titles.scroll(out, TITLE_KEYS, frametime, state);
                self.hexen2_draw_keys(out, frame);
            }
            MenuState::Help => {
                if let Some(page) = MENU_HEXEN2_HELP.get(self.help_page) {
                    out.push(Placed {
                        anchor: Anchor::Screen,
                        item: HudItem::Backdrop {
                            path: (*page).to_owned(),
                        },
                    });
                }
            }
            MenuState::Quit => {
                // H2-27.10: drawn over the menu it came from, as `m_recursiveDraw` does.
                if let Some(from) = self.quit_from {
                    self.hexen2_draw_state(from, frame, out, events);
                }
                self.draw_credits(out, frametime, events);
            }
        }
    }

    /// `M_DrawBigString (72, 60 + i*20, item)` for each item.
    fn big_items(&self, out: &mut Vec<Placed>, items: &[&str]) {
        let mut y = BIG_TOP;
        for item in items {
            self.hexen2.font.string(out, BIG_X, y, item);
            y = y.saturating_add(BIG_SPACING);
        }
    }

    /// `M_Keys_Draw` (H2-27.14).
    fn hexen2_draw_keys(&self, out: &mut Vec<Placed>, frame: &MenuFrame) {
        let top = self.hexen2.keys_top;
        if top > 0 {
            character(out, KEYS_ARROW_X, KEYS_TOP, KEYS_ARROW_UP);
        }
        if top.saturating_add(KEYS_SIZE) < MENU_HEXEN2_BINDINGS.len() {
            let bottom = KEYS_TOP
                .saturating_add(i32_of(KEYS_SIZE.saturating_sub(1)).saturating_mul(CHAR_SIZE));
            character(out, KEYS_ARROW_X, bottom, KEYS_ARROW_DOWN);
        }
        let mut y = KEYS_TOP;
        for i in top..top.saturating_add(KEYS_SIZE) {
            let Some((_, label)) = MENU_HEXEN2_BINDINGS.get(i) else {
                break;
            };
            Ink::High.print(out, KEYS_LABEL_X, y, label.as_bytes());
            match frame.bound.get(i) {
                Some([Some(first), second]) => {
                    Ink::High.print(out, KEYS_BOUND_X, y, first.as_bytes());
                    if let Some(second) = second {
                        let x = KEYS_BOUND_X
                            .saturating_add(i32_of(first.len()).saturating_mul(CHAR_SIZE));
                        Ink::High.print(out, x.saturating_add(CHAR_SIZE), y, b"or");
                        let x = x.saturating_add(KEYS_OR_COLUMNS.saturating_mul(CHAR_SIZE));
                        Ink::High.print(out, x, y, second.as_bytes());
                    }
                }
                _ => Ink::High.print(out, KEYS_BOUND_X, y, b"???"),
            }
            y = y.saturating_add(CHAR_SIZE);
        }
        let row = KEYS_TOP
            .saturating_add(i32_of(self.keys_cursor.saturating_sub(top)).saturating_mul(CHAR_SIZE));
        if self.grab {
            Ink::High.print(
                out,
                KEYS_GRAB_X,
                KEYS_PROMPT_Y,
                b"Press a key or button for this action",
            );
            character(out, KEYS_CURSOR_X, row, b'=');
        } else {
            Ink::High.print(
                out,
                KEYS_HINT_X,
                KEYS_PROMPT_Y,
                b"Enter to change, backspace to clear",
            );
            character(out, KEYS_CURSOR_X, row, blinking(frame.realtime));
        }
    }

    /// `M_Quit_Draw`'s "`LinePos += host_frametime*1.75;`" (H2-27.10): the credits a host
    /// frame further on, round to the start past their end, the second credits from the third
    /// time round, with the mission pack's CD track.
    fn scroll_credits(&mut self, frametime: f64, events: &mut Vec<MenuEvent>) {
        let scroll = &mut self.hexen2.scroll;
        scroll.line = f32_of(f64::from(scroll.line) + frametime * CREDITS_SPEED);
        let lines = self.hexen2.credits().len();
        let end = lines.saturating_add(QUIT_SIZE).saturating_add(2);
        let scroll = &mut self.hexen2.scroll;
        if f64::from(scroll.line) > f64::from(u32::try_from(end).unwrap_or(u32::MAX)) {
            scroll.line = 0.0;
            scroll.steve = false;
            scroll.times = scroll.times.saturating_add(1);
            if scroll.times >= 2 {
                scroll.credits = Credits::Second;
                if self.hexen2.portals() {
                    events.push(MenuEvent::PlayCd {
                        track: CREDITS_TRACK,
                    });
                }
            }
        }
    }

    /// `M_Quit_Draw` (H2-27.10): the credits scrolled on by `frametime`, the second credits
    /// from the third time round with their sound, and the mission pack's CD track.
    fn draw_credits(
        &mut self,
        out: &mut Vec<Placed>,
        frametime: Option<f64>,
        events: &mut Vec<MenuEvent>,
    ) {
        if let Some(frametime) = frametime {
            self.scroll_credits(frametime, events);
        }
        text_box(out, 0, 0, CREDITS_BOX_WIDTH, CREDITS_BOX_LINES);
        let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
        let header: [(Ink, &[u8]); 4] = [
            (Ink::High, b"Hexen II"),
            (Ink::High, b"by Raven Software"),
            (Ink::White, version.as_bytes()),
            (Ink::White, b"preview host"),
        ];
        let mut y = CREDITS_HEADER_Y;
        for (ink, line) in header {
            let half = i32_of(line.len()).saturating_mul(CHAR_SIZE) >> 1;
            ink.print(out, MENU_CENTRE.saturating_sub(half), y, line);
            y = y.saturating_add(CHAR_SIZE);
        }
        let scroll = self.hexen2.scroll;
        if scroll.line > CREDITS_STEVE_AT && !scroll.steve && scroll.credits == Credits::Second {
            events.push(MenuEvent::Sound(CREDITS_STEVE));
            self.hexen2.scroll.steve = true;
        }
        let credits = self.hexen2.credits();
        // "`place = floor(LinePos); y -= floor((LinePos - place) * 8);`"
        let line = f64::from(scroll.line);
        let place = line.floor();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "spec H2-27.10: `floor` of a position from 0, stored in an int"
        )]
        let (first, offset) = (
            place as usize,
            ((line - place) * f64::from(CHAR_SIZE)).floor() as i32,
        );
        let mut y = CREDITS_TOP.saturating_sub(offset);
        for i in 0..QUIT_SIZE {
            let at = i.saturating_add(first);
            let Some(index) = at.checked_sub(QUIT_SIZE) else {
                y = y.saturating_add(CHAR_SIZE);
                continue;
            };
            let Some(text) = credits.get(index) else {
                break;
            };
            let ink = if text.starts_with(' ') {
                Ink::White
            } else {
                Ink::High
            };
            ink.print(out, CREDITS_X, y, text.as_bytes());
            y = y.saturating_add(CHAR_SIZE);
        }
        // The strips that hide the lines as they scroll in and out.
        let top = CREDITS_TOP.saturating_sub(CHAR_SIZE);
        let bottom = top.saturating_add(i32_of(QUIT_SIZE).saturating_mul(CHAR_SIZE));
        let mut x = CREDITS_X;
        for _ in 0..CREDITS_STRIPS {
            pic(out, "gfx/box_mm2.lmp", LmpX::At(x), top);
            pic(out, "gfx/box_mm2.lmp", LmpX::At(x), bottom);
            x = x.saturating_add(CHAR_SIZE);
        }
        let prompt = b"Press y to exit";
        Ink::White.print(out, QUIT_PRESS_X, bottom.saturating_add(CHAR_SIZE), prompt);
    }
}

/// "Press y to exit"'s left edge, `16 + (10 * 8)`.
const QUIT_PRESS_X: i32 = 96;

/// An index or a length as an `i32` for a position.
fn i32_of(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// Row `row`'s top in Hexen II's lists, `60 + row*8`.
fn list_y(row: usize) -> i32 {
    i32_of(row)
        .saturating_mul(CHAR_SIZE)
        .saturating_add(LIST_TOP)
}

/// The spinning cursor at item `cursor` (H2-27.3): `menudot` `(int)(realtime * 10) % 8 + 1`
/// at 43, `54 + cursor * 20`.
fn big_cursor(out: &mut Vec<Placed>, cursor: usize, realtime: f64) {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "spec H2-27.3: `(int)(realtime * 10)`, toward zero, of a time from 0"
    )]
    let frame = ((realtime.max(0.0) * DOT_RATE) as usize)
        .checked_rem(DOTS.len())
        .unwrap_or(0);
    let y = i32_of(cursor)
        .saturating_mul(BIG_SPACING)
        .saturating_add(DOT_TOP);
    if let Some(dot) = DOTS.get(frame) {
        pic(out, dot, LmpX::At(DOT_X), y);
    }
}

impl MenuSettings {
    /// `M_AdjustSliders (dir)` at Hexen II's row `cursor` (H2-27.14): `raven/menu3.wav`, then the
    /// row's setting moved or turned over.
    fn hexen2_adjust(&self, cursor: usize, dir: i32, events: &mut Vec<MenuEvent>) {
        events.push(MenuEvent::Sound(SOUND_ADJUST));
        let mut set = |name: &'static str, value: f32| events.push(MenuEvent::Set { name, value });
        let toggled = |value: f32| if value == 0.0 { 1.0 } else { 0.0 };
        match cursor {
            OPT_SCRSIZE => {
                // "`scr_viewsize.integer + dir * 10`", kept within 30 and 130 as
                // `SCR_CalcRefdef` keeps it.
                let size = self.viewsize.trunc()
                    + VIEWSIZE_STEP * f32::from(i8::try_from(dir).unwrap_or(0));
                set("viewsize", size.clamp(VIEWSIZE_MIN, VIEWSIZE_MAX));
            }
            OPT_GAMMA => set(
                "gamma",
                super::step(self.gamma, dir.saturating_neg(), GAMMA_STEP, GAMMA_MIN, 1.0),
            ),
            OPT_MOUSESPEED => set(
                "sensitivity",
                super::step(
                    self.sensitivity,
                    dir,
                    SENSITIVITY_STEP,
                    SENSITIVITY_MIN,
                    SENSITIVITY_MAX,
                ),
            ),
            OPT_MUSICTYPE => self.hexen2.music.step(dir, events),
            OPT_MUSICVOL => set(
                "bgmvolume",
                super::step(self.bgmvolume, dir, VOLUME_STEP, 0.0, 1.0),
            ),
            OPT_SNDVOL => set(
                "volume",
                super::step(self.volume, dir, VOLUME_STEP, 0.0, 1.0),
            ),
            OPT_ALWAYRUN => {
                let speed = if self.forwardspeed > WALK_SPEED {
                    WALK_SPEED
                } else {
                    RUN_SPEED
                };
                set("cl_forwardspeed", speed);
                set("cl_backspeed", speed);
            }
            OPT_INVMOUSE => set("m_pitch", -self.m_pitch),
            OPT_ALWAYSMLOOK => {
                let line = match self.hexen2.mlook {
                    MouseLook::Held => "-mlook",
                    MouseLook::Released => "+mlook",
                };
                events.push(MenuEvent::Run(line.to_owned()));
            }
            OPT_CROSSHAIR => set("crosshair", toggled(self.hexen2.crosshair)),
            OPT_CHASE_ACTIVE => set("chase_active", toggled(self.hexen2.chase_active)),
            OPT_USEMOUSE => set("_enable_mouse", toggled(self.hexen2.enable_mouse)),
            _ => {}
        }
    }

    /// `M_Options_Draw` of uHexen2's software build (H2-27.14): each label right-aligned to 22
    /// columns from 16, the sliders, the music type and the checkboxes at 220, and the cursor at
    /// 200.
    fn draw_hexen2_options(&self, out: &mut Vec<Placed>, cursor: usize, realtime: f64) {
        for (row, label) in OPTIONS_LABELS.iter().enumerate() {
            let x = OPTIONS_LABEL_X.saturating_add(
                i32_of(OPTIONS_LABEL_COLUMNS.saturating_sub(label.len())).saturating_mul(CHAR_SIZE),
            );
            Ink::High.print(out, x, list_y(row), label.as_bytes());
        }
        let v = f64::from;
        let sliders = [
            (
                OPT_SCRSIZE,
                (v(self.viewsize) - v(VIEWSIZE_MIN)) / (v(VIEWSIZE_MAX) - v(VIEWSIZE_MIN)),
            ),
            (OPT_GAMMA, (1.0 - v(self.gamma)) / (1.0 - v(GAMMA_MIN))),
            (
                OPT_MOUSESPEED,
                (v(self.sensitivity) - v(SENSITIVITY_MIN))
                    / (v(SENSITIVITY_MAX) - v(SENSITIVITY_MIN)),
            ),
            (OPT_MUSICVOL, v(self.bgmvolume)),
            (OPT_SNDVOL, v(self.volume)),
        ];
        for (row, range) in sliders {
            slider(out, list_y(row), range);
        }
        Ink::High.print(
            out,
            OPTIONS_VALUE_X,
            list_y(OPT_MUSICTYPE),
            self.hexen2.music.words(),
        );
        let checkboxes = [
            (OPT_ALWAYRUN, self.forwardspeed > WALK_SPEED),
            (OPT_INVMOUSE, self.m_pitch < 0.0),
            (OPT_ALWAYSMLOOK, self.hexen2.mlook == MouseLook::Held),
            (OPT_USEMOUSE, self.hexen2.enable_mouse != 0.0),
            (OPT_CROSSHAIR, self.hexen2.crosshair != 0.0),
            (OPT_CHASE_ACTIVE, self.hexen2.chase_active != 0.0),
        ];
        for (row, on) in checkboxes {
            let text: &[u8] = if on { b"on" } else { b"off" };
            Ink::High.print(out, OPTIONS_VALUE_X, list_y(row), text);
        }
        character(out, OPTIONS_CURSOR_X, list_y(cursor), blinking(realtime));
    }
}

/// The options' labels, by row, the video row's not drawn without a video menu (H2-27.14).
const OPTIONS_LABELS: [&str; OPT_VIDEO] = [
    "Customize controls",
    "Go to console",
    "Reset to defaults",
    "Screen size",
    "Brightness",
    "Mouse Speed",
    "Music Type",
    "Music Volume",
    "Sound Volume",
    "Always Run",
    "Invert Mouse",
    "Mouse Look",
    "Use Mouse",
    "Show Crosshair",
    "Chase Mode",
];
/// "we use 22 character option titles".
const OPTIONS_LABEL_COLUMNS: usize = 22;

/// `M_DrawSlider (220, y, range)` (H2-27.14): the range kept within 0 and 1, characters 256
/// and 258 around ten 257s, and 259 at `x + (SLIDER_RANGE-1)*8 * range`.
fn slider(out: &mut Vec<Placed>, y: i32, range: f64) {
    let x = OPTIONS_VALUE_X;
    let range = range.clamp(0.0, 1.0);
    high(out, x.saturating_sub(CHAR_SIZE), y, SLIDER_LEFT);
    let mut cx = x;
    for _ in 0..SLIDER_RANGE {
        high(out, cx, y, SLIDER_TRACK);
        cx = cx.saturating_add(CHAR_SIZE);
    }
    high(out, cx, y, SLIDER_RIGHT);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec H2-27.14: C's float argument to M_DrawCharacter's int, toward zero"
    )]
    let knob = (f64::from(x) + f64::from((SLIDER_RANGE - 1) * CHAR_SIZE) * range) as i32;
    high(out, knob, y, SLIDER_KNOB);
}

/// The specks of gold `Draw_FadeScreen` draws each frame, "`for (c = 0 ; c < 40 ; c++)`"
/// (H2-27.13).
pub const SPECKS: usize = 40;
/// How far a speck's corner may start above and left of the screen, and its least side:
/// "`bx = (rand() % vid.width) - 20;`", "`ex = bx + (rand() % 40) + 20;`" (H2-27.13).
const SPECK_LEAST: i32 = 20;
/// The range a speck's side adds to its least, "`rand() % 40`" (H2-27.13).
const SPECK_SPREAD: i32 = 40;

/// One of the gold squares uHexen2's GL `Draw_FadeScreen` lays over the view behind a menu:
/// the four `rand ()` values it draws for one, in its order, its place read against the
/// screen's size when it is drawn (H2-27.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Speck([i32; 4]);

impl Speck {
    /// The speck's four draws from `random`: its left, its top, its width and its height.
    pub fn draw(random: &mut dyn Random) -> Self {
        let left = random.rand();
        let top = random.rand();
        let width = random.rand();
        let height = random.rand();
        Self([left, top, width, height])
    }

    /// Its corners on a screen `[width, height]`: "`bx = (rand() % vid.width) - 20; by =
    /// (rand() % vid.height) - 20; ex = bx + (rand() % 40) + 20; ey = by + (rand() % 40) +
    /// 20;`", then each clamped to the screen.
    #[must_use]
    pub fn corners(self, screen: [i32; 2]) -> [[i32; 2]; 2] {
        let [left, top, width, height] = self.0;
        let start = |draw: i32, side: i32| {
            draw.checked_rem(side)
                .unwrap_or(0)
                .saturating_sub(SPECK_LEAST)
        };
        let end = |from: i32, draw: i32| {
            from.saturating_add(draw.checked_rem(SPECK_SPREAD).unwrap_or(0))
                .saturating_add(SPECK_LEAST)
        };
        let [bx, by] = [start(left, screen[0]), start(top, screen[1])];
        let [ex, ey] = [end(bx, width), end(by, height)];
        [
            [bx.max(0), by.max(0)],
            [ex.min(screen[0]), ey.min(screen[1])],
        ]
    }
}

/// `M_DrawCharacter (x, y, 256 + ch)`: a character of the font's second half.
fn high(out: &mut Vec<Placed>, x: i32, y: i32, ch: u8) {
    out.push(Placed {
        anchor: Anchor::Centered,
        item: HudItem::HighChar { x, y, ch },
    });
}

/// `M_ScanSaves`' reading of a Hexen II `info.dat` (H2-27.7): `fscanf (f, "%i\n",
/// &version)`, which must be `SAVEGAME_VERSION`, then `fscanf (f, "%79s\n", name)`, the first
/// 39 characters kept and each `_` made a space; `None` when either fails.
#[must_use]
pub fn hexen2_save_comment(text: &[u8]) -> Option<Vec<u8>> {
    let rest = text.trim_ascii_start();
    let digits = rest
        .iter()
        .enumerate()
        .take_while(|&(i, &c)| c.is_ascii_digit() || (i == 0 && (c == b'-' || c == b'+')))
        .count();
    let version: i64 = core::str::from_utf8(rest.get(..digits)?)
        .ok()?
        .parse()
        .ok()?;
    if version != SAVEGAME_VERSION {
        return None;
    }
    let rest = rest.get(digits..).unwrap_or_default().trim_ascii_start();
    let name: Vec<u8> = rest
        .iter()
        .take_while(|c| !c.is_ascii_whitespace())
        .take(SAVEGAME_SCAN_LENGTH)
        .take(SAVEGAME_COMMENT_LENGTH)
        .map(|&c| if c == b'_' { b' ' } else { c })
        .collect();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests;
