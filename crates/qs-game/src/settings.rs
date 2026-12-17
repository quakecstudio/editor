// SPDX-License-Identifier: GPL-3.0-or-later

//! The client's settings as the preview host reads them each frame (CON-7.4): what the console
//! and the options menu set, turned into what the view, the frame and the mixer use.

use qc_vm::convert::float_to_int;
use qs_client::{
    BarSettings, CenterWrap, CrosshairSettings, DynamicLightSettings, IdleSettings, LcdSettings,
    ScreenSettings, ViewSettings,
};
use qs_render::{
    Canvases, GlowSetting, Glows, LitWater, Look, ModelDepth, Play, PlayerColors, StyleLerp,
};

/// `r_lerplightstyles 2`, from which every change blends (REND-5.8).
const ALWAYS_LERP: f32 = 2.0;

/// What the host does with the client's settings in one frame (CON-7.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HostSettings {
    /// The view's settings: `viewsize` (VIEW-3.6), and `gamma` for the blend table in
    /// GLQuake's look (VIEW-4.7, REND-13.14).
    pub(crate) view: ViewSettings,
    /// The `screen.c` and `console.c` settings (VIEW-7.1).
    pub(crate) screen: ScreenSettings,
    /// The `gamma` setting for the frame: `Play` raises the whole frame by it in QuakeSpasm's
    /// look and leaves the frame alone in GLQuake's (`Look::frame_gamma`, REND-13.14).
    pub(crate) frame_gamma: f32,
    /// The `contrast` setting, which `Play` multiplies the whole frame by in QuakeSpasm's look
    /// (`Look::frame_contrast`, REND-13.14).
    pub(crate) contrast: f32,
    /// The mixer's master volume, `volume` (SND-5.4).
    pub(crate) volume: f32,
    /// The CD music's volume, `bgmvolume` (SND-6.2).
    pub(crate) music: f32,
    /// The server's `teamplay`, which id's status bar reads for Rogue's team colours
    /// (HUD-5.4).
    pub(crate) teamplay: f32,
    /// The later engines' drawing settings (CON-7.6).
    pub(crate) drawing: DrawingSettings,
    /// Hexen II's status bar's settings (H2-23.8).
    pub(crate) bar: BarSettings,
}

/// The later engines' drawing settings as the host reads them each frame (CON-7.6): Ironwail's
/// `r_lerplightstyles` (REND-5.8) and `gl_zfix` (REND-1.16), and `r_litwater` (REND-2.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrawingSettings {
    pub(crate) style_lerp: StyleLerp,
    pub(crate) zfix: ModelDepth,
    pub(crate) water: LitWater,
    /// `gl_nocolors` (REND-4.14).
    pub(crate) colors: PlayerColors,
    /// QuakeSpasm's screen settings (REND-13.10).
    pub(crate) canvases: Canvases,
    /// `r_wateralpha` where the game registers it, Hexen II (H2-22.4).
    pub(crate) water_alpha: Option<f32>,
    /// `gl_playermip.integer`, Hexen II's (H2-22.9).
    pub(crate) player_mip: i32,
    /// `gl_glows`, `gl_missile_glows` and `gl_other_glows`, Hexen II's (H2-22.11).
    pub(crate) glows: Glows,
}

impl DrawingSettings {
    /// The settings `setting` gives by name, one it lacks 0 (CON-7.6).
    pub(crate) fn read(setting: impl Fn(&str) -> Option<f32>) -> Self {
        let water_alpha = setting("r_wateralpha");
        let setting = |name: &str| setting(name).unwrap_or(0.0);
        Self {
            water_alpha,
            player_mip: float_to_int(setting("gl_playermip")),
            // "`if ((gl_glows.integer && ...) || (gl_missile_glows.integer && ...) || ...)`"
            glows: Glows {
                torches: GlowSetting::of(float_to_int(setting("gl_glows"))),
                missiles: GlowSetting::of(float_to_int(setting("gl_missile_glows"))),
                others: GlowSetting::of(float_to_int(setting("gl_other_glows"))),
            },
            canvases: Canvases::read(setting),
            // "`if (!r_lerplightstyles.value) f = 0.0;`" and "`if (r_lerplightstyles.value <
            // 2.f && ...) n = k;`".
            style_lerp: match setting("r_lerplightstyles") {
                0.0 => StyleLerp::Off,
                value if value < ALWAYS_LERP => StyleLerp::SkipAbrupt,
                _ => StyleLerp::Always,
            },
            // "`if (!gl_zfix.value ...) zfix = 0;`"
            zfix: if setting("gl_zfix") == 0.0 {
                ModelDepth::AsDrawn
            } else {
                ModelDepth::Behind
            },
            // "`cl.worldmodel->haslitwater && r_litwater.value`"
            water: if setting("r_litwater") == 0.0 {
                LitWater::Unlit
            } else {
                LitWater::Lit
            },
            // "`if (currententity->colormap != vid.colormap && !gl_nocolors.value)`"
            colors: if setting("gl_nocolors") == 0.0 {
                PlayerColors::Worn
            } else {
                PlayerColors::Off
            },
        }
    }

    /// `play` drawing the next frame as the settings say.
    pub(crate) const fn apply(self, play: &mut Play) {
        play.style_lerp = self.style_lerp;
        play.zfix = self.zfix;
        play.water = self.water;
        play.colors = self.colors;
        play.canvases = self.canvases;
        play.player_mip = self.player_mip;
        play.glows = self.glows;
        if let Some(alpha) = self.water_alpha {
            play.water_alpha = alpha;
        }
    }
}

impl HostSettings {
    /// `play` drawing the next frame as the settings say: its gamma, contrast and drawing.
    pub(crate) const fn apply(self, play: &mut Play) {
        play.gamma = self.frame_gamma;
        play.contrast = self.contrast;
        self.drawing.apply(play);
    }

    /// How a centre print the client is about to read is kept: the rerelease's
    /// `scr_usekfont` as `setting` gives it now, one it lacks 0 (RRE-5.2). `SCR_CenterPrint`
    /// reads the setting when the text is printed, so the host gives this to a client before
    /// each read of its messages, the first of a new client among them.
    pub(crate) fn center_wrap(setting: impl Fn(&str) -> Option<f32>) -> CenterWrap {
        CenterWrap::from_setting(setting("scr_usekfont").unwrap_or(0.0))
    }

    /// The settings `setting` gives by name, one it lacks 0 (CON-7.4), in the look `look`.
    pub(crate) fn read(setting: impl Fn(&str) -> Option<f32>, look: Look) -> Self {
        let drawing = DrawingSettings::read(&setting);
        let setting = |name: &str| setting(name).unwrap_or(0.0);
        let gamma = setting("gamma");
        Self {
            // VIEW-6.2: every setting of the view, as `view.c` and `screen.c` read them.
            view: ViewSettings {
                rollspeed: setting("cl_rollspeed"),
                rollangle: setting("cl_rollangle"),
                bob: setting("cl_bob"),
                bobcycle: setting("cl_bobcycle"),
                bobup: setting("cl_bobup"),
                centermove: setting("v_centermove"),
                centerspeed: setting("v_centerspeed"),
                centerrollspeed: setting("v_centerrollspeed"),
                forwardspeed: setting("cl_forwardspeed"),
                kicktime: setting("v_kicktime"),
                kickroll: setting("v_kickroll"),
                kickpitch: setting("v_kickpitch"),
                idle: IdleSettings {
                    scale: setting("v_idlescale"),
                    cycles: ["v_ipitch_cycle", "v_iyaw_cycle", "v_iroll_cycle"].map(setting),
                    levels: ["v_ipitch_level", "v_iyaw_level", "v_iroll_level"].map(setting),
                },
                offsets: ["scr_ofsx", "scr_ofsy", "scr_ofsz"].map(setting),
                viewsize: setting("viewsize"),
                fov: setting("fov"),
                cshiftpercent: setting("gl_cshiftpercent"),
                contentblend: setting("v_contentblend"),
                gamma: look.blend_gamma(gamma),
                crosshair: CrosshairSettings {
                    crosshair: setting("crosshair"),
                    offset: ["cl_crossx", "cl_crossy"].map(setting),
                    color: setting("crosshaircolor"),
                },
                lcd: LcdSettings {
                    x: setting("lcd_x"),
                    yaw: setting("lcd_yaw"),
                },
                // H2-20.4: Hexen II's GL build's.
                lights: DynamicLightSettings::read(
                    setting("gl_colored_dynamic_lights"),
                    setting("gl_extra_dynamic_lights"),
                ),
            },
            // VIEW-7.1: `screen.c`'s and `console.c`'s.
            screen: ScreenSettings::read(setting),
            // H2-23.8: `cl_playerclass.integer`, `dm_mode` and `barspeed`.
            bar: BarSettings {
                class: float_to_int(setting("_cl_playerclass")),
                dm_mode: setting("dm_mode"),
                barspeed: setting("barspeed"),
            },
            frame_gamma: gamma,
            contrast: setting("contrast"),
            volume: setting("volume"),
            music: setting("bgmvolume"),
            teamplay: setting("teamplay"),
            drawing,
        }
    }
}

#[cfg(test)]
mod tests;
