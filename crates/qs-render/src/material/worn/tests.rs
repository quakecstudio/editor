// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: an image that is not there fails the test"
)]

use qs_units::Vec3;

use super::*;
use crate::images::{ImageFiles, Reading};
use crate::material::{AlphaTest, Blend, DepthWrite};
use crate::mesh::Image;
use crate::mesh::tests::palette;
use crate::picture::tests::solid;

type Color = [u8; RGBA_BYTES];

const RED: Color = [200, 0, 0, 255];
const GREEN: Color = [0, 200, 0, 255];
const BLUE: Color = [0, 0, 200, 255];
const SEEN_THROUGH: Color = [200, 100, 50, 51];
const WHITE: Color = [255; RGBA_BYTES];
const BLACK: Color = [0, 0, 0, 255];

/// A model's surface whose material is `script`, in a game with `files`.
#[derive(Clone, Copy)]
struct Spec<'a> {
    name: &'a str,
    script: &'a str,
    files: &'a [(&'a str, Color)],
    /// The image that the skin itself has in each of its places.
    own: Option<Color>,
    entity: EntityPass,
    time: f32,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            name: "a/skin",
            script: "{ { map $diffuse } }",
            files: &[],
            own: None,
            entity: EntityPass::Opaque,
            time: 0.0,
        }
    }
}

impl Spec<'_> {
    /// The first texel of each pass's image, and the pass.
    fn drawn(self) -> Vec<(Color, Drawn)> {
        let file = |name: &str| self.files.iter().find(|(known, _)| *known == name);
        let palette = palette();
        let files = ImageFiles {
            read: &|name| file(name).map(|(_, color)| solid([1, 1], *color)),
            rank: &|name| file(name).map(|_| 0),
            palette: &palette,
        };
        let mut images = ModelImages::new(files, "progs/a.iqm");
        let own = self.own.map(|color| {
            let image = Image {
                width: 1,
                height: 1,
                rgba: color.to_vec(),
            };
            images.add(image, Reading::default())
        });
        let skin = SkinImages {
            diffuse: own,
            shirt: own,
            trousers: own,
        };
        let material = Material::of_script(self.name, self.script, &|_| None);
        let worn = Worn::new(material, skin, &mut images);
        let images = images.into_images();
        let mut surface = Surface {
            places: vec![Vec3::ZERO],
            textures: vec![[0.0, 0.0]],
            normals: vec![Vec3::new(0.0, 0.0, 1.0)],
            light: vec![[1.0; 3]],
            indices: vec![0, 0, 0],
        };
        let wearer = Wearer {
            mixing: Mixing::Over,
            color: [1.0; 3],
            alpha: 1.0,
            shirt: [1.0; 3],
            trousers: [1.0; 3],
        };
        let eye = [
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let sight = Sight::new(eye, self.time);
        worn.draw(&mut surface, (&wearer, self.entity), &sight)
            .into_iter()
            .map(|pass| {
                let image = &images[pass.image].image;
                (image.rgba.first_chunk().copied().unwrap_or_default(), pass)
            })
            .collect()
    }

    fn colors(self) -> Vec<Color> {
        self.drawn().into_iter().map(|(color, _)| color).collect()
    }
}

// spec FTEMAT-7.6: an image that is not there is black, and the checker for the skin's
#[test]
fn a_pass_has_the_image_that_it_names() {
    let of = |script, files| {
        Spec {
            script,
            files,
            ..Spec::default()
        }
        .colors()
    };
    let files = &[("a/one.tga", RED)][..];
    assert_eq!(of("{ { map a/one } }", files), [RED]);
    assert_eq!(of("{ { map a/none } }", files), [BLACK]);
    assert_eq!(
        of("{ program lightmapped\n { map $lightmap } }", files),
        [WHITE]
    );
    assert_eq!(
        of("{ { map a/one } { map $whiteimage } }", files),
        [RED, WHITE]
    );
    let checker = of("{ { map $diffuse } }", files);
    assert_eq!(checker.len(), 1);
    assert!(![RED, WHITE, BLACK].contains(&checker[0]), "{checker:?}");
}

// spec FTEMAT-7.8: the images of a skin: its own, those that the material names, and those with the
// names of the material's image
#[test]
fn a_skin_has_its_images() {
    let of = |map: &str, files: &[(&str, Color)], own| {
        Spec {
            script: &format!("{{ diffusemap b/said\n fullbrightmap b/glows\n {{ map {map} }} }}"),
            files,
            own,
            ..Spec::default()
        }
        .colors()
    };
    let said = &[
        ("b/said.tga", RED),
        ("a/skin.tga", GREEN),
        ("b/glows.tga", BLUE),
        ("b/said_luma.tga", GREEN),
    ][..];
    assert_eq!(of("$diffuse", said, None), [RED]);
    assert_eq!(of("$diffuse", said, Some(BLUE)), [BLUE]);
    assert_eq!(of("$diffuse", &said[1..], None), [GREEN]);
    assert_eq!(of("$fullbright", said, None), [BLUE]);
    assert_eq!(of("$fullbright", &said[3..], None), [GREEN]);
    for (map, end) in [
        ("$fullbright", "_luma"),
        ("$fullbright", "_glow"),
        ("$upperoverlay", "_shirt"),
        ("$loweroverlay", "_pants"),
    ] {
        for stem in ["b/said", "a/skin"] {
            let file = format!("{stem}{end}.tga");
            assert_eq!(of(map, &[(&file, RED)], None), [RED], "{map} {file}");
        }
        // What is not there is no pass.
        assert!(of(map, &[("a/skin.tga", RED)], None).is_empty(), "{map}");
    }
    assert_eq!(of("$upperoverlay", &[], Some(BLUE)), [BLUE]);
    assert_eq!(of("$loweroverlay", &[], Some(BLUE)), [BLUE]);
}

// spec FTEMAT-7.9: the first image of a pass names those that the script does not
#[test]
fn an_image_names_the_others() {
    let of = |images: &str, file: &str| {
        let spec = Spec {
            script: &format!("{{ {images}\n {{ map $upperoverlay }} }}"),
            files: &[(file, RED)],
            ..Spec::default()
        };
        spec.colors().contains(&RED)
    };
    for images in [
        "{ map b/one } { map b/two }",
        "{ map $whiteimage } { map b/one }",
        "{ map32 b/one }",
        "{ animmap 1 b/one b/two\n }",
        "{ map $whiteimage\n nextbundle\n map b/one }",
        "{ tcgen environment\n map b/two } { map b/one }",
        "{ map b/two } diffusemap b/one",
        "{ clampmap b/two } { map b/one }",
    ] {
        assert!(of(images, "b/one_shirt.tga"), "{images}");
        assert!(!of(images, "b/two_shirt.tga"), "{images}");
    }
    // It is the skin's own image too, before that with the material's name, and as it is.
    let skin = Spec {
        script: "{ { map $diffuse } { map b/one } }",
        files: &[("b/one.tga", SEEN_THROUGH), ("a/skin.tga", GREEN)],
        ..Spec::default()
    };
    assert_eq!(skin.colors()[0], SEEN_THROUGH);
}

// spec FTEMAT-7.4: only images with the material's own name are sought beside the model
#[test]
fn a_script_says_where_its_images_are() {
    let of = |script: &str, file: &str| {
        Spec {
            name: "skin",
            script,
            files: &[(file, RED)],
            ..Spec::default()
        }
        .colors()
        .contains(&RED)
    };
    for folder in ["progs", "models"] {
        let other = format!("{folder}/one.tga");
        assert!(!of("{ { map one } }", &other), "{other}");
        assert!(
            !of("{ diffusemap one\n { map $diffuse } }", &other),
            "{other}"
        );
        assert!(of("{ { map $diffuse } }", &format!("{folder}/skin.tga")));
        let shirt = format!("{folder}/skin_shirt.tga");
        assert!(of("{ { map $upperoverlay } }", &shirt));
    }
    assert!(of("{ { map one } }", "textures/one.tga"));
}

// spec FTEMAT-7.8: the image of a material's name is solid, unless the name starts with a brace
#[test]
fn a_skin_is_solid_unless_it_has_holes() {
    let of = |name, files| {
        Spec {
            name,
            files,
            ..Spec::default()
        }
        .colors()
    };
    let [red, green, blue, _] = SEEN_THROUGH;
    let solid = [red, green, blue, 255];
    assert_eq!(of("a/skin", &[("a/skin.tga", SEEN_THROUGH)]), [solid]);
    let holes = &[("progs/{skin.tga", SEEN_THROUGH)][..];
    assert_eq!(of("{skin", holes), [SEEN_THROUGH]);
}

// spec FTEMAT-8.1: `animmap` shows its images in turn
#[test]
fn images_take_turns() {
    let at = |time| {
        Spec {
            script: "{ { animmap 2 a/one a/two a/three } }",
            files: &[
                ("a/one.tga", RED),
                ("a/two.tga", GREEN),
                ("a/three.tga", BLUE),
            ],
            time,
            ..Spec::default()
        }
        .colors()[0]
    };
    let shown = [0.0, 0.4, 0.6, 1.1, 1.6].map(at);
    assert_eq!(shown, [RED, RED, GREEN, BLUE, RED]);
}

// spec FTEMAT-6.1: what shows nothing has no passes
#[test]
fn nothing_is_drawn_of_nothing() {
    for script in [
        "{ surfaceparm nodraw\n { map a/one } }",
        "{ { map $currentrender } }",
    ] {
        let spec = Spec {
            script,
            ..Spec::default()
        };
        assert!(spec.colors().is_empty(), "{script}");
    }
}

// spec FTEMAT-8.3: when a surface is drawn
// spec FTEMAT-8.6: what is drawn of an entity that is seen through
#[test]
fn an_entity_is_seen_through() {
    let of = |script, entity| {
        let spec = Spec {
            script,
            entity,
            ..Spec::default()
        };
        let drawn = spec.drawn();
        (drawn[0].1.sort, drawn[0].1.state)
    };
    const PLAIN: &str = "{ { map $whiteimage } }";
    let (sort, state) = of(PLAIN, EntityPass::Opaque);
    assert_eq!((sort, state.blend), (Sort::Opaque, None));
    let (sort, through) = of(PLAIN, EntityPass::Alpha);
    assert_eq!(
        (sort, through.blend, through.test),
        (Sort::Blend, Some(Blend::ALPHA), AlphaTest::Above0)
    );
    assert_eq!(through.write, state.write);
    assert_eq!(state.write, DepthWrite::Writes);

    let replaced = "{ { map $whiteimage\n blendfunc gl_one gl_zero } }";
    assert_eq!(of(replaced, EntityPass::Alpha).1.blend, Some(Blend::ALPHA));
    let holes = "{ { map $whiteimage\n blendfunc add\n alphafunc ge128 } }";
    let (_, state) = of(holes, EntityPass::Alpha);
    assert_eq!(
        (state.blend, state.test),
        (Some(Blend::ALPHA), AlphaTest::Above0)
    );
    // One that mixes already stays as it is, and its place may be later still.
    let adds = "{ sort additive\n { map $whiteimage\n blendfunc add } }";
    let (sort, state) = of(adds, EntityPass::Alpha);
    assert_eq!((sort, state.blend), (Sort::Additive, Some(Blend::ADD)));
    assert_eq!(of(adds, EntityPass::Opaque).1, state);
    let portal = "{ sort portal\n { map $whiteimage } }";
    assert_eq!(of(portal, EntityPass::Alpha).0, Sort::Portal);
}
