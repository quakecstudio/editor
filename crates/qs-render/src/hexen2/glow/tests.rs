// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap or index is a failed test; the values are computed as \
              the port does"
)]

use qs_client::normalize_fast;
use qs_units::Vec3;

use super::{Glow, GlowAt, GlowKind, GlowSetting, GlowVertex, Glows};
use crate::hexen2::Rotates;
use crate::sprite::Eye;

const ALL: Glows = Glows {
    torches: GlowSetting::On,
    missiles: GlowSetting::On,
    others: GlowSetting::On,
};

/// An eye at the origin looking along x, right along -y and up along z.
const EYE: Eye = Eye {
    origin: Vec3::ZERO,
    forward: Vec3::new(1.0, 0.0, 0.0),
    right: Vec3::new(0.0, -1.0, 0.0),
    up: Vec3::new(0.0, 0.0, 1.0),
};

fn at(origin: Vec3) -> GlowAt {
    GlowAt {
        origin,
        yaw: 0.0,
        rotates: Rotates::No,
        time: 0.0,
    }
}

fn drawn(glow: Glow, at: GlowAt, glows: Glows, styles: &[&[u8]]) -> Vec<GlowVertex> {
    let letters = |n: usize| styles.get(n).copied();
    let mut out = Vec::new();
    glow.triangles(at, &EYE, (glows, &letters), &mut out);
    out
}

// spec H2-22.11: Mod_SetAliasModelExtraFlags gives a model its glow by the first name it
// matches, case aside, over the count of characters given; a count past a name's end needs
// the model's name to end there, and models/shard also its length
#[test]
fn a_models_name_gives_its_glow() {
    let kind = |name: &str| Glow::of(name).map(|g| g.kind);
    assert_eq!(kind("models/rflmtrch.mdl"), Some(GlowKind::Torch));
    assert_eq!(kind("MODELS/Flame2.MDL"), Some(GlowKind::Torch));
    assert_eq!(kind("models/eflmtrch.mdl"), Some(GlowKind::EgyptTorch));
    assert_eq!(kind("models/i_gmana.mdl"), Some(GlowKind::Other));
    assert_eq!(kind("models/spike.mdl"), Some(GlowKind::Missile));
    assert_eq!(kind("models/shardice.mdl"), Some(GlowKind::Missile));
    // "models/castrch" is compared over 15 characters, its end with them.
    assert_eq!(kind("models/castrch.mdl"), None);
    assert_eq!(kind("models/castrch"), Some(GlowKind::Torch));
    // models/shard needs a name of 12 characters.
    assert_eq!(kind("models/shard.mdl"), None);
    assert_eq!(kind("models/shard"), Some(GlowKind::Missile));
    assert_eq!(kind("progs/spike.mdl"), None);
    assert_eq!(kind(""), None);
    assert_eq!(
        Glow::of("models/iceshot2.mdl").unwrap().color,
        [0.25, 0.25, 1.0]
    );
    assert_eq!(
        Glow::of("models/sucwp1p.mdl").unwrap().color,
        [8.0, 0.2, 0.2]
    );
    // "for mana, make it bit bigger": only the third mana's.
    assert_eq!(Glow::of("models/i_btmana.mdl").unwrap().radius, 25.0);
    assert_eq!(Glow::of("models/i_bmana.mdl").unwrap().radius, 20.0);
}

// spec H2-22.11: a glow is a fan of 16 triangles toward the eye by its radius, its rim of 17
// points around the origin across the view from angle 2 pi down to 0, black; its colour
// times its distance over 1024 to at most 1, times its style's letter's flicker over 255, or
// 256 over 255 for a style of no letters
#[test]
fn a_glow_is_a_fan_toward_the_eye() {
    let glow = Glow::of("models/fireball.mdl").unwrap();
    let origin = [512.0, 0.0, 0.0];
    let out = drawn(glow, at(Vec3::from(origin)), ALL, &[]);
    assert_eq!(out.len(), 16 * 3);
    let (toward, distance) = normalize_fast(Vec3::from(origin));
    let intensity = (1.0 - (1024.0 - distance) / 1024.0) * 256.0 / 255.0;
    let centre = out[0];
    assert_eq!(centre.position, [origin[0] - toward.x() * 20.0, 0.0, 0.0]);
    assert_eq!(
        centre.color,
        [intensity, 0.25 * intensity, 0.25 * intensity]
    );
    // The first rim point is at 2 pi, along the view's right; the fan's last at 0.
    let first = out[1];
    assert_eq!(first.color, [0.0; 3]);
    assert!(
        (first.position[1] + 20.0).abs() < 1e-3,
        "{:?}",
        first.position
    );
    assert_eq!(out[47].position, [512.0, -20.0, 0.0]);
    // Each triangle starts at the centre and joins two neighbouring rim points.
    for (n, triangle) in out.chunks(3).enumerate() {
        assert_eq!(triangle[0], centre, "{n}");
        if let Some(next) = out.get(n * 3 + 4) {
            assert_eq!(triangle[2], *next, "{n}");
        }
    }
    // Far off the intensity is 1; style 6's letter at (int)(time*10) % length flickers it.
    let far = drawn(glow, at(Vec3::new(4096.0, 0.0, 0.0)), ALL, &[]);
    assert_eq!(far[0].color[0], 256.0 / 255.0);
    let styles: [&[u8]; 7] = [b"", b"", b"", b"", b"", b"", b"am"];
    let dark = drawn(glow, at(Vec3::new(4096.0, 0.0, 0.0)), ALL, &styles);
    assert_eq!(dark[0].color, [0.0; 3]);
    let lit = GlowAt {
        time: 0.1,
        ..at(Vec3::new(4096.0, 0.0, 0.0))
    };
    assert_eq!(drawn(glow, lit, ALL, &styles)[0].color[0], 264.0 / 255.0);
}

// spec H2-22.11: no glow is drawn with its setting off or with the eye within its radius;
// a torch flickers by style 1, a missile by style 6 and a mana by style 11
#[test]
fn a_glow_is_drawn_by_its_setting_and_distance() {
    let missile = Glow::of("models/fireball.mdl").unwrap();
    let off = Glows {
        missiles: GlowSetting::Off,
        ..ALL
    };
    assert!(drawn(missile, at(Vec3::new(512.0, 0.0, 0.0)), off, &[]).is_empty());
    assert!(drawn(missile, at(Vec3::new(15.0, 0.0, 0.0)), ALL, &[]).is_empty());
    assert!(!drawn(missile, at(Vec3::new(30.0, 0.0, 0.0)), ALL, &[]).is_empty());
    // The distance is Q_sqrt's estimate, which at 20 is past the radius.
    let (_, estimate) = normalize_fast(Vec3::new(20.0, 0.0, 0.0));
    assert!(estimate > 20.0);
    assert!(!drawn(missile, at(Vec3::new(20.0, 0.0, 0.0)), ALL, &[]).is_empty());
    let dark: &[u8] = b"a";
    let mut styles: [&[u8]; 12] = [b""; 12];
    for (name, style) in [
        ("models/flame.mdl", 1),
        ("models/fireball.mdl", 6),
        ("models/i_bmana.mdl", 11),
    ] {
        styles[style] = dark;
        let glow = Glow::of(name).unwrap();
        assert_eq!(
            drawn(glow, at(Vec3::new(4096.0, 0.0, 0.0)), ALL, &styles)[0].color,
            [0.0; 3]
        );
        styles[style] = b"";
    }
    assert_eq!(GlowSetting::of(0), GlowSetting::Off);
    assert_eq!(GlowSetting::of(-1), GlowSetting::On);
    assert_eq!(
        Glows::default(),
        Glows {
            torches: GlowSetting::Off,
            missiles: GlowSetting::On,
            others: GlowSetting::Off
        }
    );
}

// spec H2-22.11: a torch's glow is 8 up, an Egyptian torch's 8 out along its yaw and 16 up,
// and an EF_ROTATE model's floats as the model does
#[test]
fn a_glow_moves_with_its_flame() {
    let origin = [4096.0, 0.0, 0.0];
    let centre = |name: &str, at: GlowAt| drawn(Glow::of(name).unwrap(), at, ALL, &[])[0];
    let plain = centre("models/i_bmana.mdl", self::at(Vec3::from(origin))).position;
    let torch = centre("models/flame.mdl", self::at(Vec3::from(origin))).position;
    assert_eq!(torch, [plain[0], plain[1], plain[2] + 8.0]);
    let egypt = GlowAt {
        yaw: 90.0,
        ..self::at(Vec3::from(origin))
    };
    let egypt = centre("models/eflmtrch.mdl", egypt).position;
    assert!((egypt[0] - plain[0]).abs() < 1e-3);
    assert_eq!((egypt[1], egypt[2]), (8.0, 16.0));
    let float = GlowAt {
        rotates: Rotates::Yes,
        time: 0.5,
        ..self::at(Vec3::from(origin))
    };
    let lift = ((4096.0_f64 + 1.5).sin() * 5.5) as f32;
    assert_eq!(centre("models/i_bmana.mdl", float).position[2], lift);
}
