// SPDX-License-Identifier: GPL-3.0-or-later

//! The client's settings as the host reads them (CON-7.4).

use std::collections::HashMap;

use qs_client::{
    CenterWrap, CrosshairSettings, DynamicLightSettings, ExtraLights, IdleSettings, LcdSettings,
    LightColors, ViewSettings,
};
use qs_render::Look;

use super::HostSettings;

/// id's defaults for the four settings the host reads (CON-7.1: `viewsize` 100, `gamma` 1,
/// `volume` 0.7, `bgmvolume` 1), with `changed` over them, read in `look`.
fn read(changed: &[(&str, f32)], look: Look) -> HostSettings {
    let mut values: HashMap<&str, f32> = [
        ("viewsize", 100.0),
        ("gamma", 1.0),
        ("volume", 0.7),
        ("bgmvolume", 1.0),
    ]
    .into_iter()
    .collect();
    values.extend(changed.iter().copied());
    HostSettings::read(|name| values.get(name).copied(), look)
}

// spec CON-7.4: each setting the options menu changes and the host reads in the frame changes
// what the host does with it, and only that: `viewsize` the view (VIEW-3.6), `gamma` the whole
// frame in QuakeSpasm's look (REND-13.14), `volume` the mixer (SND-5.4), `bgmvolume` the music
// (SND-6.2)
#[test]
fn each_option_reaches_what_the_host_does() {
    let base = read(&[], Look::QuakeSpasm);
    assert_eq!(base.view.viewsize, 100.0);
    assert_eq!((base.frame_gamma, base.view.gamma), (1.0, 1.0));
    assert_eq!((base.volume, base.music), (0.7, 1.0));

    let smaller = read(&[("viewsize", 30.0)], Look::QuakeSpasm);
    assert_eq!(smaller.view.viewsize, 30.0);
    assert_eq!(
        HostSettings {
            view: base.view,
            ..smaller
        },
        base
    );

    let brighter = read(&[("gamma", 0.5)], Look::QuakeSpasm);
    assert_eq!(brighter.frame_gamma, 0.5);
    // QuakeSpasm's look corrects the frame, not the blend table.
    assert_eq!(brighter.view.gamma, 1.0);
    assert_eq!(
        HostSettings {
            frame_gamma: 1.0,
            ..brighter
        },
        base
    );

    let quiet = read(&[("volume", 0.0)], Look::QuakeSpasm);
    assert_eq!(quiet.volume, 0.0);
    assert_eq!(
        HostSettings {
            volume: 0.7,
            ..quiet
        },
        base
    );

    let no_music = read(&[("bgmvolume", 0.0)], Look::QuakeSpasm);
    assert_eq!(no_music.music, 0.0);
    assert_eq!(
        HostSettings {
            music: 1.0,
            ..no_music
        },
        base
    );
}

// spec CON-7.4: in GLQuake's look `gamma` builds the blend table (VIEW-4.7); every view
// setting is read by its name (VIEW-6.2); a setting the world lacks reads as 0
// spec VIEW-6.2: every setting of the view is read by its name each frame
#[test]
fn gamma_goes_to_the_blend_table_in_glquakes_look() {
    let brighter = read(&[("gamma", 0.6)], Look::GlQuake);
    assert_eq!((brighter.frame_gamma, brighter.view.gamma), (0.6, 0.6));
    let values: HashMap<&str, f32> = [
        ("cl_rollspeed", 1.0),
        ("cl_rollangle", 2.0),
        ("cl_bob", 3.0),
        ("cl_bobcycle", 4.0),
        ("cl_bobup", 5.0),
        ("v_centermove", 6.0),
        ("v_centerspeed", 7.0),
        ("v_centerrollspeed", 7.5),
        ("cl_forwardspeed", 8.0),
        ("v_kicktime", 9.0),
        ("v_kickroll", 10.0),
        ("v_kickpitch", 11.0),
        ("v_idlescale", 12.0),
        ("v_ipitch_cycle", 13.0),
        ("v_iyaw_cycle", 14.0),
        ("v_iroll_cycle", 15.0),
        ("v_ipitch_level", 16.0),
        ("v_iyaw_level", 17.0),
        ("v_iroll_level", 18.0),
        ("scr_ofsx", 19.0),
        ("scr_ofsy", 20.0),
        ("scr_ofsz", 21.0),
        ("viewsize", 22.0),
        ("fov", 23.0),
        ("gl_cshiftpercent", 24.0),
        ("v_contentblend", 25.0),
        ("gamma", 0.8),
        ("crosshair", 26.0),
        ("cl_crossx", 27.0),
        ("cl_crossy", 28.0),
        ("crosshaircolor", 29.0),
        ("lcd_x", 30.0),
        ("lcd_yaw", 31.0),
        ("gl_colored_dynamic_lights", 1.0),
        ("gl_extra_dynamic_lights", -1.5),
    ]
    .into_iter()
    .collect();
    let view = HostSettings::read(|name| values.get(name).copied(), Look::QuakeSpasm).view;
    assert_eq!(
        view,
        ViewSettings {
            rollspeed: 1.0,
            rollangle: 2.0,
            bob: 3.0,
            bobcycle: 4.0,
            bobup: 5.0,
            centermove: 6.0,
            centerspeed: 7.0,
            centerrollspeed: 7.5,
            forwardspeed: 8.0,
            kicktime: 9.0,
            kickroll: 10.0,
            kickpitch: 11.0,
            idle: IdleSettings {
                scale: 12.0,
                cycles: [13.0, 14.0, 15.0],
                levels: [16.0, 17.0, 18.0],
            },
            offsets: [19.0, 20.0, 21.0],
            viewsize: 22.0,
            fov: 23.0,
            cshiftpercent: 24.0,
            contentblend: 25.0,
            gamma: 1.0,
            crosshair: CrosshairSettings {
                crosshair: 26.0,
                offset: [27.0, 28.0],
                color: 29.0,
            },
            lcd: LcdSettings { x: 30.0, yaw: 31.0 },
            lights: DynamicLightSettings {
                colors: LightColors::Colored,
                extra: ExtraLights::On,
            },
        }
    );
    let none = HostSettings::read(|_| None, Look::GlQuake);
    assert_eq!(
        (none.view.viewsize, none.view.gamma, none.frame_gamma),
        (0.0, 0.0, 0.0)
    );
    assert_eq!((none.volume, none.music), (0.0, 0.0));
    let contrast = HostSettings::read(|name| (name == "contrast").then_some(1.5), Look::QuakeSpasm);
    assert_eq!(contrast.contrast, 1.5);
}

// spec RRE-5.2: scr_usekfont at any value but 0 wraps the centre prints a client is about to
// read; at 0, or with no such setting, it does not
#[test]
fn the_font_setting_wraps_centre_prints() {
    let wrap = |value: Option<f32>| {
        HostSettings::center_wrap(|name| (name == "scr_usekfont").then_some(value).flatten())
    };
    assert_eq!(wrap(None), CenterWrap::Off);
    assert_eq!(wrap(Some(0.0)), CenterWrap::Off);
    for value in [1.0, -1.0, 0.5] {
        assert_eq!(wrap(Some(value)), CenterWrap::Kfont, "{value}");
    }
    // Only that setting is asked for.
    assert_eq!(
        HostSettings::center_wrap(|name| (name != "scr_usekfont").then_some(1.0)),
        CenterWrap::Off
    );
}

// spec CON-7.6: the later engines' drawing settings reach the frame: r_lerplightstyles 0 holds,
// below 2 skips abrupt changes, from 2 blends all; gl_zfix and r_litwater are off only at 0;
// each is what Play draws the next frame with
#[test]
#[expect(clippy::unwrap_used, reason = "test code: 768 bytes are a palette")]
fn the_later_engines_settings_reach_the_frame() {
    use qs_render::{LitWater, ModelDepth, Palette, Pics, Play, StyleLerp};
    let at = |changed: &[(&str, f32)]| read(changed, Look::QuakeSpasm).drawing;
    let on = at(&[
        ("r_lerplightstyles", 1.0),
        ("gl_zfix", 1.0),
        ("r_litwater", 1.0),
    ]);
    assert_eq!(on.style_lerp, StyleLerp::SkipAbrupt);
    assert_eq!(on.zfix, ModelDepth::Behind);
    assert_eq!(on.water, LitWater::Lit);
    let off = at(&[
        ("r_lerplightstyles", 0.0),
        ("gl_zfix", 0.0),
        ("r_litwater", 0.0),
    ]);
    assert_eq!(off.style_lerp, StyleLerp::Off);
    assert_eq!(off.zfix, ModelDepth::AsDrawn);
    assert_eq!(off.water, LitWater::Unlit);
    assert_eq!(
        at(&[("r_lerplightstyles", 2.0)]).style_lerp,
        StyleLerp::Always
    );
    assert_eq!(
        at(&[("r_lerplightstyles", 1.5)]).style_lerp,
        StyleLerp::SkipAbrupt
    );
    assert_eq!(at(&[("gl_zfix", 0.5)]).zfix, ModelDepth::Behind);
    assert_eq!(
        at(&[]).zfix,
        ModelDepth::AsDrawn,
        "a setting the world lacks reads as 0"
    );
    let mut play = Play::new(Palette::read(&[0; 768]).unwrap(), Pics::new(), b"");
    off.apply(&mut play);
    assert_eq!(
        (play.style_lerp, play.zfix, play.water),
        (StyleLerp::Off, ModelDepth::AsDrawn, LitWater::Unlit)
    );
    on.apply(&mut play);
    assert_eq!(
        (play.style_lerp, play.zfix, play.water),
        (StyleLerp::SkipAbrupt, ModelDepth::Behind, LitWater::Lit)
    );
}

// spec H2-22.4: r_wateralpha, which only Hexen II registers, is the alpha Play draws its
// translucent entities with; a game without it keeps Play's
#[test]
#[expect(clippy::unwrap_used, reason = "test code: 768 bytes are a palette")]
fn the_water_alpha_reaches_the_frame_where_registered() {
    use qs_render::{Palette, Pics, Play};
    let mut play = Play::new(Palette::read(&[0; 768]).unwrap(), Pics::new(), b"");
    let kept = play.water_alpha;
    read(&[], Look::GlQuake).drawing.apply(&mut play);
    assert_eq!(play.water_alpha, kept);
    read(&[("r_wateralpha", 0.33)], Look::GlQuake)
        .drawing
        .apply(&mut play);
    assert_eq!(play.water_alpha, 0.33);
}

// spec H2-22.11: gl_glows, gl_missile_glows and gl_other_glows reach the frame, each on when
// its integer is not 0
#[test]
#[expect(clippy::unwrap_used, reason = "test code: 768 bytes are a palette")]
fn the_glow_settings_reach_the_frame() {
    use qs_render::{GlowSetting, Glows, Palette, Pics, Play};
    let mut play = Play::new(Palette::read(&[0; 768]).unwrap(), Pics::new(), b"");
    read(
        &[
            ("gl_glows", 1.0),
            ("gl_missile_glows", 0.5),
            ("gl_other_glows", -2.0),
        ],
        Look::GlQuake,
    )
    .drawing
    .apply(&mut play);
    assert_eq!(
        play.glows,
        Glows {
            torches: GlowSetting::On,
            missiles: GlowSetting::Off,
            others: GlowSetting::On,
        }
    );
}
