// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the pictures drawn over the game: the status bar, the console and the menus.

use qc_progs::OpcodeSet;
use qs_client::{
    BarTexts, BigFont, ClassColors, Client, GameState, GameStateMut, Hexen2, Hexen2Bar,
    InfoStrings, MENU_BIGFONT, MENU_BIGFONT_OLD, MENU_BIGFONT_SIZES, MENU_HEXEN2_HELP,
    MENU_HEXEN2_PICTURES, Menu, PuzzleNames,
};
use qs_render::{Palette, Pics};
use qs_vfs::{MissionPack, StdFs, Vfs};
use qs_wad::QPic;

use super::files::{GameFiles, host_strings, required};
use crate::Error;
use crate::args::Args;

/// The 2D pictures the HUD and the console read from files rather than `gfx.wad` (HUD-2,
/// CON-3.2).
const LMPS: [&str; 42] = [
    "gfx/ranking.lmp",
    "gfx/complete.lmp",
    "gfx/inter.lmp",
    "gfx/finale.lmp",
    "gfx/conback.lmp",
    // `SCR_DrawPause`'s and `SCR_DrawLoading`'s (VIEW-7.6, VIEW-7.7).
    "gfx/pause.lmp",
    "gfx/loading.lmp",
    // The menus' (MENU).
    "gfx/qplaque.lmp",
    "gfx/ttl_main.lmp",
    "gfx/mainmenu.lmp",
    "gfx/ttl_sgl.lmp",
    "gfx/sp_menu.lmp",
    "gfx/menudot1.lmp",
    "gfx/menudot2.lmp",
    "gfx/menudot3.lmp",
    "gfx/menudot4.lmp",
    "gfx/menudot5.lmp",
    "gfx/menudot6.lmp",
    "gfx/help0.lmp",
    "gfx/help1.lmp",
    "gfx/help2.lmp",
    "gfx/help3.lmp",
    "gfx/help4.lmp",
    "gfx/help5.lmp",
    "gfx/box_tl.lmp",
    "gfx/box_ml.lmp",
    "gfx/box_bl.lmp",
    "gfx/box_tm.lmp",
    "gfx/box_mm.lmp",
    "gfx/box_mm2.lmp",
    "gfx/box_bm.lmp",
    "gfx/box_tr.lmp",
    "gfx/box_mr.lmp",
    "gfx/box_br.lmp",
    "gfx/p_option.lmp",
    "gfx/ttl_cstm.lmp",
    "gfx/p_load.lmp",
    "gfx/p_save.lmp",
    "gfx/bigbox.lmp",
    "gfx/menuplyr.lmp",
    "gfx/p_multi.lmp",
    "gfx/mp_menu.lmp",
];
/// Hexen II's font, `Draw_Init`'s `char_texture` (H2-23.1).
const HEXEN2_CONCHARS: &str = "gfx/menu/conchars.lmp";
/// Hexen II's console background, `Draw_Init`'s `conback` (H2-23.10).
const HEXEN2_CONBACK: &str = "gfx/menu/conback.lmp";
/// Hexen II's backtile, `Draw_Init`'s `draw_backtile` (H2-23.9).
const HEXEN2_BACKTILE: &str = "gfx/menu/backtile.lmp";
/// `CL_LoadPuzzleStrings`' file (H2-23.7).
const HEXEN2_PUZZLES: &str = "puzzles.txt";
/// `playerTranslation`, which `FindColor` reads (H2-23.6).
const HEXEN2_PLAYER_COLORS: &str = "gfx/player.lmp";
/// `infolist.txt`, the mission pack's objectives (H2-24.4).
const HEXEN2_OBJECTIVES: &str = "infolist.txt";

/// Reads every picture `client`'s game draws, its colours from `palette`.
pub(super) fn load_pictures(
    search_path: &Vfs<StdFs>,
    palette: &Palette,
    client: &mut Client,
) -> Result<Pics, Error> {
    let mut pics = Pics::new();
    match (required(search_path, "gfx.wad"), client.fteqw_settings()) {
        (Err(_), Some(_)) => pics.add_built_in(palette),
        (wad, _) => pics
            .add_wad(&wad?, palette)
            .map_err(|e| Error::Load(e.to_string()))?,
    }
    for lmp in LMPS {
        if let Ok(bytes) = required(search_path, lmp) {
            pics.add_lmp(lmp, &bytes, palette)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
    }
    match client.game_state_mut() {
        GameStateMut::Hexen2(hexen2) => {
            load_hexen2_pictures(search_path, palette, &mut pics, hexen2)?;
        }
        GameStateMut::Quake | GameStateMut::QuakeWorld(_) => {}
    }
    Ok(pics)
}

/// Adds Hexen II's own pictures to `pics`, and gives its status bar its texts.
fn load_hexen2_pictures(
    search_path: &Vfs<StdFs>,
    palette: &Palette,
    pics: &mut Pics,
    hexen2: &mut Hexen2,
) -> Result<(), Error> {
    // H2-23.1: Hexen II's own font, which `Draw_Init` fails without.
    pics.add_hexen2_conchars(&required(search_path, HEXEN2_CONCHARS)?, palette)
        .map_err(|e| Error::Load(e.to_string()))?;
    // H2-23.9: the backtile around the view, which `Draw_Init` fails without too.
    pics.add_hexen2_backtile(&required(search_path, HEXEN2_BACKTILE)?, palette)
        .map_err(|e| Error::Load(e.to_string()))?;
    // H2-23.10: the console's background, which `Draw_Init` fails without as well.
    pics.add_hexen2_conback(&required(search_path, HEXEN2_CONBACK)?, palette)
        .map_err(|e| Error::Load(e.to_string()))?;
    // H2-23.7: `CL_LoadPuzzleStrings`, nothing without the file.
    let puzzles = required(search_path, HEXEN2_PUZZLES).map_or_else(
        |_| PuzzleNames::default(),
        |bytes| PuzzleNames::parse(&bytes),
    );
    // H2-23.2: the bar's pictures, each one `Draw_CachePic` would find.
    for lmp in Hexen2Bar::pictures(&puzzles) {
        if let Ok(bytes) = required(search_path, &lmp) {
            pics.add_lmp(&lmp, &bytes, palette)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
    }
    // H2-27: the menus' pictures, the help pages opaque as `Draw_CachePicNoTrans` loads
    // them, and the big font with its 0s transparent.
    for lmp in MENU_HEXEN2_PICTURES {
        if let Ok(bytes) = required(search_path, lmp) {
            pics.add_lmp(lmp, &bytes, palette)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
    }
    for lmp in MENU_HEXEN2_HELP {
        if let Ok(bytes) = required(search_path, lmp) {
            pics.add_opaque_lmp(lmp, &bytes, palette)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
    }
    if let Ok(bytes) =
        required(search_path, MENU_BIGFONT).or_else(|_| required(search_path, MENU_BIGFONT_OLD))
    {
        pics.add_hexen2_bigfont(&bytes, palette)
            .map_err(|e| Error::Load(e.to_string()))?;
    }
    // H2-24.5: the intermissions' pictures, their transparent index drawn white.
    for lmp in Hexen2::intermission_pictures() {
        if let Ok(bytes) = required(search_path, lmp) {
            pics.add_opaque_lmp(lmp, &bytes, palette)
                .map_err(|e| Error::Load(e.to_string()))?;
        }
    }
    // H2-24.4: `CL_LoadInfoStrings`, the mission pack's objectives, which it needs.
    let objectives = match hexen2.mission_pack() {
        MissionPack::Present => {
            InfoStrings::parse(&required(search_path, HEXEN2_OBJECTIVES).map_err(|_| {
                Error::Load("CL_LoadInfoStrings: couldn't load infolist.txt".to_owned())
            })?)
            .ok_or_else(|| Error::Load("CL_LoadInfoStrings: no string lines found".to_owned()))?
        }
        MissionPack::Absent => InfoStrings::default(),
    };
    hexen2.set_bar_texts(BarTexts {
        // H2-23.2: the status bar reads the lines `Host_GetString` does.
        strings: host_strings(search_path)?
            .lines()
            .map(<[u8]>::to_vec)
            .collect(),
        puzzles,
        class_colors: required(search_path, HEXEN2_PLAYER_COLORS)
            .ok()
            .map(ClassColors::new),
        objectives,
    });
    Ok(())
}

impl GameFiles {
    /// The menus of the game `client` plays (MENU, H2-27): Hexen II's, with the big font's
    /// widths `M_Init` reads from `fontsize.lmp` or measures from the font, else Quake's.
    pub(crate) fn menu(&self, client: &Client) -> Menu {
        let Some(hexen2) = (match client.game_state() {
            GameState::Hexen2(state) => Some(&**state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }) else {
            return Menu::new();
        };
        let font = self
            .read(MENU_BIGFONT_SIZES)
            .and_then(|sizes| {
                let font = BigFont::from_sizes(&sizes);
                if font.is_none() {
                    // `M_Init`'s "Unexpected file size (%ld) for %s".
                    tracing::info!(
                        "Unexpected file size ({}) for {MENU_BIGFONT_SIZES}",
                        sizes.len()
                    );
                }
                font
            })
            .or_else(|| {
                let bytes = self
                    .read(MENU_BIGFONT)
                    .or_else(|| self.read(MENU_BIGFONT_OLD))?;
                let pic = QPic::parse(&bytes).ok()?;
                Some(BigFont::measure(pic.width, pic.pixels))
            })
            .unwrap_or_default();
        Menu::hexen2(hexen2.mission_pack(), font)
    }
}

impl Args {
    /// The game's palette, at the brightness the command line or the look asks for.
    pub(super) fn palette(&self, search_path: &Vfs<StdFs>) -> Result<Palette, Error> {
        let gamma = self.gamma.unwrap_or_else(|| self.drawn_look().gamma());
        let palette = match (required(search_path, "gfx/palette.lmp"), self.opcodes) {
            (Err(_), OpcodeSet::Fteqw) => Palette::built_in(),
            (bytes, _) => Palette::read(&bytes?).map_err(|e| Error::Load(e.to_string()))?,
        };
        Ok(palette
            .with_gamma(gamma)
            .with_glowing(self.definition.into()))
    }
}
