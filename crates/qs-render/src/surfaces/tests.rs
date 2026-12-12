// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Anisotropy, AnisotropyChange, Fullbrights, ModeChange, Overbright, SurfaceEffect,
    SurfaceSettings, Surfaces, TEXTURE_MODE_DEFAULT, TextureMode, atoi,
};
use crate::look::Look;

/// The settings as QuakeSpasm ships them, but `changed`.
fn settings(changed: &[(&str, f32)]) -> impl Fn(&str) -> Option<f32> {
    let changed: Vec<(String, f32)> = changed.iter().map(|&(n, v)| (n.to_owned(), v)).collect();
    move |name| {
        changed
            .iter()
            .find(|(n, _)| n == name)
            .map(|&(_, v)| v)
            .or(Some(1.0))
    }
}

// spec REND-13.16: QuakeSpasm takes an exact name, renames a name in another case or a number
// from 1 to 6 to the mode's own name, and refuses the rest, printing it and writing the mode
// in use back
#[test]
fn quakespasm_s_texture_mode_changes() {
    let mode = TextureMode::LinearMipmapLinear;
    let change = |text| mode.change(text, Look::QuakeSpasm);
    assert_eq!(change("GL_NEAREST"), ModeChange::Take(TextureMode::Nearest));
    assert_eq!(change("gl_nearest"), ModeChange::Rename("GL_NEAREST"));
    assert_eq!(change("1"), ModeChange::Rename("GL_NEAREST"));
    assert_eq!(change("5"), ModeChange::Rename("GL_LINEAR_MIPMAP_NEAREST"));
    assert_eq!(change(" 6x"), ModeChange::Rename("GL_LINEAR_MIPMAP_LINEAR"));
    for refused in ["0", "7", "-1", "", "GL_BILINEAR"] {
        assert_eq!(
            change(refused),
            ModeChange::Refuse {
                line: format!("\"{refused}\" is not a valid texturemode\n"),
                restore: "GL_LINEAR_MIPMAP_LINEAR",
            },
            "{refused}"
        );
    }
    for mode in TextureMode::ALL {
        assert_eq!(
            mode.change(mode.name(), Look::QuakeSpasm),
            ModeChange::Take(mode)
        );
    }
}

// spec REND-13.16: GLQuake takes a name in any case and refuses the rest with "bad filter
// name", numbers included
#[test]
fn glquake_s_texture_mode_changes() {
    let mode = TextureMode::LinearMipmapNearest;
    let change = |text| mode.change(text, Look::GlQuake);
    assert_eq!(
        change("gl_nearest_mipmap_linear"),
        ModeChange::Take(TextureMode::NearestMipmapLinear)
    );
    assert_eq!(
        change("2"),
        ModeChange::Refuse {
            line: "bad filter name\n".to_owned(),
            restore: "GL_LINEAR_MIPMAP_NEAREST",
        }
    );
}

// spec REND-13.16: atoi as C reads it: white space, a sign, the digits up to the first that
// is not
#[test]
fn atoi_reads_as_c_does() {
    assert_eq!(atoi("42"), 42);
    assert_eq!(atoi("  -3z"), -3);
    assert_eq!(atoi("+7"), 7);
    assert_eq!(atoi("x1"), 0);
    assert_eq!(atoi(""), 0);
    assert_eq!(atoi("-"), 0);
    assert_eq!(atoi("99999999999999999999999"), i64::MAX);
}

// spec REND-13.17: below 1 the setting is written "1", above 16 "16", else taken with its
// fraction dropped
#[test]
fn anisotropy_is_held_to_one_to_sixteen() {
    assert_eq!(Anisotropy::change(0.5), AnisotropyChange::Write("1"));
    assert_eq!(Anisotropy::change(-2.0), AnisotropyChange::Write("1"));
    assert_eq!(Anisotropy::change(16.5), AnisotropyChange::Write("16"));
    assert_eq!(
        Anisotropy::change(1.0),
        AnisotropyChange::Take(Anisotropy(1))
    );
    assert_eq!(
        Anisotropy::change(4.9),
        AnisotropyChange::Take(Anisotropy(4))
    );
    assert_eq!(
        Anisotropy::change(16.0),
        AnisotropyChange::Take(Anisotropy(16))
    );
    assert_eq!(Anisotropy::default().clamp(), 1);
}

// spec REND-13.15: QuakeSpasm's gl_fullbrights 0 and gl_overbright 0 light the surfaces as
// GLQuake does; GLQuake's look reads neither
#[test]
fn the_settings_choose_the_fullbrights_and_overbright() {
    let mut read = SurfaceSettings::new(Look::QuakeSpasm);
    let text = Some(TEXTURE_MODE_DEFAULT);
    let (surfaces, effects) = read.read(Look::QuakeSpasm, text, settings(&[]));
    assert_eq!((surfaces, effects), (Surfaces::default(), Vec::new()));
    let off = settings(&[("gl_fullbrights", 0.0), ("gl_overbright", 0.0)]);
    let (surfaces, _) = read.read(Look::QuakeSpasm, text, &off);
    assert_eq!(
        (surfaces.fullbrights, surfaces.overbright),
        (Fullbrights::Lit, Overbright::Plain)
    );
    let mut glquake = SurfaceSettings::new(Look::GlQuake);
    let on = settings(&[("gl_texture_anisotropy", 8.0)]);
    let (surfaces, effects) = glquake.read(Look::GlQuake, text, on);
    assert_eq!((surfaces, effects), (Look::GlQuake.surfaces(), Vec::new()));
    // A setting no one registered is as it ships.
    let (surfaces, _) = read.read(Look::QuakeSpasm, None, |_| None);
    assert_eq!(surfaces, Surfaces::default());
}

// spec REND-13.21: gl_overbright_models is a setting in QuakeSpasm's look, 1 as it ships;
// GLQuake's look has none and does not double a model
#[test]
fn the_overbright_models_setting_is_read() {
    let mut read = SurfaceSettings::new(Look::QuakeSpasm);
    let text = Some(TEXTURE_MODE_DEFAULT);
    let (surfaces, _) = read.read(Look::QuakeSpasm, text, settings(&[]));
    assert_eq!(surfaces.models, Overbright::Doubled);
    let off = settings(&[("gl_overbright_models", 0.0)]);
    let (surfaces, _) = read.read(Look::QuakeSpasm, text, &off);
    assert_eq!(
        (surfaces.models, surfaces.overbright),
        (Overbright::Plain, Overbright::Doubled)
    );
    let mut glquake = SurfaceSettings::new(Look::GlQuake);
    let on = settings(&[("gl_overbright_models", 1.0)]);
    let (surfaces, _) = glquake.read(Look::GlQuake, text, on);
    assert_eq!(surfaces.models, Overbright::Plain);
}

// spec REND-13.16: a change is acted on once: a rename writes the setting, which is then
// taken; a refusal prints once and writes the mode in use back; GLQuake's look takes the
// shipped text as its own GL_LINEAR_MIPMAP_NEAREST until it changes
// spec REND-13.17: an anisotropy out of range is written back each time it is read
#[test]
fn the_texture_mode_setting_acts_on_a_change() {
    let mut read = SurfaceSettings::new(Look::QuakeSpasm);
    let values = settings(&[]);
    let (_, effects) = read.read(Look::QuakeSpasm, Some("gl_nearest"), &values);
    let rename = SurfaceEffect::Set {
        name: "gl_texturemode",
        text: "GL_NEAREST",
    };
    assert_eq!(effects, [rename]);
    let (surfaces, effects) = read.read(Look::QuakeSpasm, Some("GL_NEAREST"), &values);
    assert_eq!((surfaces.mode, effects), (TextureMode::Nearest, Vec::new()));
    let (_, effects) = read.read(Look::QuakeSpasm, Some("bogus"), &values);
    assert_eq!(
        effects,
        [
            SurfaceEffect::Print("\"bogus\" is not a valid texturemode\n".to_owned()),
            SurfaceEffect::Set {
                name: "gl_texturemode",
                text: "GL_NEAREST",
            },
        ]
    );
    let (_, effects) = read.read(Look::QuakeSpasm, Some("bogus"), &values);
    assert_eq!(effects, [], "unchanged: not printed again");
    let (surfaces, _) = read.read(Look::QuakeSpasm, Some("GL_NEAREST"), &values);
    assert_eq!(surfaces.mode, TextureMode::Nearest);
    let mut glquake = SurfaceSettings::new(Look::GlQuake);
    let (surfaces, _) = glquake.read(Look::GlQuake, Some(TEXTURE_MODE_DEFAULT), &values);
    assert_eq!(surfaces.mode, TextureMode::LinearMipmapNearest);
    let (surfaces, _) = glquake.read(Look::GlQuake, Some("gl_linear"), &values);
    assert_eq!(surfaces.mode, TextureMode::Linear);
    let high = settings(&[("gl_texture_anisotropy", 32.0)]);
    for _ in 0..2 {
        let (surfaces, effects) = read.read(Look::QuakeSpasm, Some("GL_NEAREST"), &high);
        assert_eq!(surfaces.anisotropy, Anisotropy(1));
        assert_eq!(
            effects,
            [SurfaceEffect::Set {
                name: "gl_texture_anisotropy",
                text: "16",
            }]
        );
    }
}

// spec H2-28.2: uHexen2 takes an exact name, renames a name in another case, and refuses the
// rest with "bad filter name", numbers included, writing the mode in use back
#[test]
fn uhexen2s_texture_mode_changes() {
    let mode = TextureMode::LinearMipmapNearest;
    let change = |text| mode.change(text, Look::Hexen2);
    assert_eq!(change("GL_NEAREST"), ModeChange::Take(TextureMode::Nearest));
    assert_eq!(change("gl_nearest"), ModeChange::Rename("GL_NEAREST"));
    for refused in ["1", "6", "", "GL_BILINEAR"] {
        assert_eq!(
            change(refused),
            ModeChange::Refuse {
                line: "bad filter name\n".to_owned(),
                restore: "GL_LINEAR_MIPMAP_NEAREST",
            },
            "{refused}"
        );
    }
    for mode in TextureMode::ALL {
        assert_eq!(
            mode.change(mode.name(), Look::Hexen2),
            ModeChange::Take(mode)
        );
    }
}

// spec H2-28.2: uHexen2 reads gl_texture_anisotropy as QuakeSpasm does, and has no
// gl_fullbrights, gl_overbright nor gl_overbright_models
#[test]
fn uhexen2_reads_the_anisotropy_alone() {
    let mut read = SurfaceSettings::new(Look::Hexen2);
    let text = Some(TEXTURE_MODE_DEFAULT);
    let on = settings(&[
        ("gl_texture_anisotropy", 8.0),
        ("gl_fullbrights", 1.0),
        ("gl_overbright", 1.0),
        ("gl_overbright_models", 1.0),
    ]);
    let (surfaces, effects) = read.read(Look::Hexen2, text, on);
    assert_eq!(
        (surfaces, effects),
        (
            Surfaces {
                anisotropy: Anisotropy(8),
                ..Look::Hexen2.surfaces()
            },
            Vec::new()
        )
    );
    let low = settings(&[("gl_texture_anisotropy", 0.0)]);
    let (_, effects) = read.read(Look::Hexen2, text, low);
    assert_eq!(
        effects,
        vec![SurfaceEffect::Set {
            name: "gl_texture_anisotropy",
            text: "1",
        }]
    );
}
