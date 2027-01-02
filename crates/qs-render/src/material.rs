// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_Finish, Shader_DefaultSkin

//! Materials: how the surface of a model is drawn, as FTEQW's scripts say it (FTEMAT).
//!
//! A material draws its passes one over the other. Each pass has an image, a colour, a place on the
//! image for each corner, and a way to mix with what is already there.

use qc_vm::convert::double_to_float;
use qs_bytes::atof::atof;
use qs_units::Vec3;

use crate::gpu::EntityPass;

mod files;
mod pass;
mod reader;
mod state;
mod surface;
mod waves;
mod words;
mod worn;

pub use files::MaterialFiles;
pub(crate) use files::{ReadFile, without_extension};
pub use reader::Dialect;
#[cfg(test)]
pub(crate) use state::Nearer;
pub use state::PassState;
pub(crate) use surface::{Sight, Surface, Wearer};
pub(crate) use worn::Worn;

/// When a material is drawn, the first of these first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sort {
    /// `SHADER_SORT_NONE`: the passes decide.
    #[default]
    Unsaid,
    Ripple,
    DeferredLight,
    Portal,
    Sky,
    Opaque,
    Decal,
    SeeThrough,
    UnlitDecal,
    Banner,
    Underwater,
    Blend,
    Additive,
    Nearest,
}

impl Sort {
    /// When the models of `pass` are drawn that have no material.
    pub(crate) const fn of(pass: EntityPass) -> Self {
        match pass {
            EntityPass::Opaque => Self::Opaque,
            EntityPass::Alpha => Self::Blend,
        }
    }

    /// Whether it is before the water or after it.
    pub(crate) fn pass(self) -> EntityPass {
        if self < Self::Blend {
            EntityPass::Opaque
        } else {
            EntityPass::Alpha
        }
    }
}

/// Which side of a triangle is not drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Hidden {
    #[default]
    Back,
    Front,
    Neither,
}

/// What a material is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Surface,
    /// `surfaceparm nodraw`.
    Nothing,
    Sky,
    /// `fogparms`: what is in it is in fog.
    Fog,
}

/// How an image is read between its texels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Filter {
    /// As the settings say.
    #[default]
    Usual,
    Nearest,
    Linear,
}

/// What is beyond an image's edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Wrap {
    /// The image again.
    #[default]
    Repeat,
    /// Its last texel.
    Clamp,
}

/// Whether the colours of an image are multiplied by its alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Alpha {
    #[default]
    Apart,
    Multiplied,
}

/// What an image is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Made {
    #[default]
    OfAFile,
    /// `$rt:`: of what a program has drawn on it.
    ByDrawing,
    /// `$cube:`: of six files, one to each side.
    OfSides,
}

/// An image that a pass names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ImageUse {
    pub name: String,
    pub wrap: Wrap,
    pub filter: Filter,
    pub alpha: Alpha,
    pub made: Made,
}

impl ImageUse {
    /// `$whiteimage`.
    pub(crate) const WHITE: &str = "$whiteimage";
    /// `$blackimage`.
    pub(crate) const BLACK: &str = "$blackimage";
    /// `missing_texture`, which no script can name.
    pub(crate) const MISSING: &str = "$missing_texture$";

    /// The image `name`, with nothing said of it.
    #[must_use]
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }
}

/// Where a pass has its image from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Source {
    /// None: the pass draws nothing.
    #[default]
    Missing,
    Image(ImageUse),
    /// `animmap`: so many of them each second.
    Frames {
        rate: f32,
        images: Vec<ImageUse>,
    },
    /// The material's own image, or the skin of the model that wears it.
    Diffuse,
    /// What of the skin shines.
    Fullbright,
    /// What of the skin is in the shirt's colour.
    Shirt,
    /// What of the skin is in the trousers' colour.
    Trousers,
    /// The light of the map, which only its own surfaces have.
    Lightmap,
    /// What is on the screen already.
    Screen,
    /// The image that a program has given its view.
    ViewImage,
}

/// The shape of a wave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Sine,
    Triangle,
    Square,
    Sawtooth,
    InverseSawtooth,
    Noise,
}

/// A value that changes with the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wave {
    pub shape: Shape,
    pub base: f32,
    pub size: f32,
    pub phase: f32,
    /// Waves in a second.
    pub rate: f32,
}

/// Where a pass has its colour from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum ColorFrom {
    /// The script does not say: white, or the vertex's where FTE has GLSL for the material.
    #[default]
    Unsaid,
    White,
    Wave(Wave),
    Entity,
    EntityInverted,
    Vertex,
    VertexInverted,
    /// The light that falls on the entity, by the way that the surface faces.
    Lighting,
    /// The same light on the entity's colour.
    EntityLighting,
    Constant([f32; 3]),
    Shirt,
    Trousers,
}

/// Where a pass has its alpha from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum AlphaFrom {
    #[default]
    Opaque,
    /// How far the eye is.
    Portal,
    Vertex,
    Entity,
    Wave(Wave),
    /// How the surface shines at the eye.
    Specular,
    Constant(f32),
}

/// Where on its image a pass draws each corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum PlaceFrom {
    #[default]
    Texture,
    Lightmap,
    /// Where the eye would see it in a mirror.
    Environment,
    Vectors([Vec3; 2]),
    Normal,
    /// The way from the eye, on an image with six sides.
    View,
}

/// A change of the places on an image, `tcmod`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moved {
    /// Turns in a second.
    Turned(f32),
    Scaled([f32; 2]),
    /// Images in a second.
    Scrolled([f32; 2]),
    Stretched(Wave),
    Transformed([f32; 6]),
    /// Base, size, phase and rate.
    Stirred([f32; 4]),
    /// One of so many across and down, each for so many seconds.
    Paged([f32; 3]),
}

/// What a colour is multiplied by before two are added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Factor {
    Zero,
    One,
    SourceColor,
    LessSourceColor,
    SourceAlpha,
    LessSourceAlpha,
    TargetColor,
    LessTargetColor,
    TargetAlpha,
    LessTargetAlpha,
}

/// How a pass is mixed with what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Blend {
    pub source: Factor,
    pub target: Factor,
}

impl Blend {
    pub(crate) const ALPHA: Self = Self::of(Factor::SourceAlpha, Factor::LessSourceAlpha);
    pub(crate) const MULTIPLIED: Self = Self::of(Factor::One, Factor::LessSourceAlpha);
    pub(crate) const FILTER: Self = Self::of(Factor::TargetColor, Factor::Zero);
    /// `filter` the other way round.
    pub(crate) const FILTER_OF_SOURCE: Self = Self::of(Factor::Zero, Factor::SourceColor);
    /// Twice the product of both.
    pub(crate) const DOUBLED: Self = Self::of(Factor::TargetColor, Factor::SourceColor);
    /// `BEF_FORCEADDITIVE`: what is there gets lighter by as much as the entity is solid.
    pub(crate) const ADDED: Self = Self::of(Factor::SourceAlpha, Factor::One);
    pub(crate) const ADD: Self = Self::of(Factor::One, Factor::One);
    /// It replaces what is there, though the script says how to mix.
    pub(crate) const OPAQUE: Self = Self::of(Factor::One, Factor::Zero);

    #[must_use]
    pub(crate) const fn of(source: Factor, target: Factor) -> Self {
        Self { source, target }
    }
}

/// Which texels a pass draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum AlphaTest {
    #[default]
    All,
    /// `gt0`.
    Above0,
    /// `lt128`.
    Below128,
    /// `ge128`.
    From128,
}

/// What a pass is drawn before or behind of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DepthTest {
    #[default]
    AsCloseOrCloser,
    Equal,
    Closer,
    Further,
    /// It is drawn over everything.
    Always,
}

/// Whether a pass hides what is drawn later and further.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DepthWrite {
    #[default]
    Leaves,
    Writes,
}

/// Which of red, green, blue and alpha a pass changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Channels(pub [bool; crate::RGBA_BYTES]);

impl Default for Channels {
    fn default() -> Self {
        Self([true; crate::RGBA_BYTES])
    }
}

/// One layer of a material.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pass {
    pub source: Source,
    pub color: ColorFrom,
    pub alpha: AlphaFrom,
    pub place: PlaceFrom,
    pub moves: Vec<Moved>,
    /// `None` when the script says nothing, and the pass replaces what is there.
    pub blend: Option<Blend>,
    pub test: AlphaTest,
    pub depth: DepthTest,
    pub write: DepthWrite,
    pub channels: Channels,
}

impl Pass {
    /// A pass of the material's own image, in the colours of its corners.
    fn of_diffuse() -> Self {
        Self {
            source: Source::Diffuse,
            color: ColorFrom::Vertex,
            write: DepthWrite::Writes,
            ..Self::default()
        }
    }
}

/// How a material moves the corners of what wears it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Deform {
    /// Along the normals, by a wave that runs over the surface at `spread` a unit.
    Wave {
        spread: f32,
        wave: Wave,
    },
    /// Along the normals, by a wave that runs over the image: its width, height and speed.
    Bulge(Vec3),
    Move {
        way: Vec3,
        wave: Wave,
    },
    /// Each four corners face the eye.
    Sprite,
    /// Each four corners turn to the eye round their long side.
    Beam,
}

/// The images that a material has beside those of its passes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Images {
    pub diffuse: Option<ImageUse>,
    pub fullbright: Option<ImageUse>,
    pub shirt: Option<ImageUse>,
    pub trousers: Option<ImageUse>,
    /// `mapname`: the name that those have before an ending which the script does not name.
    pub named: Option<String>,
}

/// How something is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Material {
    /// Its name, with what is behind a `#`.
    pub name: String,
    pub passes: Vec<Pass>,
    pub hidden: Hidden,
    pub sort: Sort,
    pub kind: Kind,
    /// `polygonoffset`: how much nearer than its place it is drawn, 1 for a decal.
    pub offset: Option<f32>,
    pub deforms: Vec<Deform>,
    pub images: Images,
    /// The name of the GLSL that FTE draws it with, empty for one that the script has itself. No
    /// GLSL is run here (FTEMAT-6.3).
    pub program: Option<String>,
    /// How far a portal is seen.
    pub portal_distance: f32,
    /// `SHADER_DEPTHWRITE`: whether a pass says what it does to the depth.
    depth_said: bool,
    /// `progblendfunc`, while there is no pass that it is of.
    program_blend: Option<Blend>,
}

/// What a name is drawn as when no script says it, `shader_gen_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Usual<'a> {
    /// `Shader_DefaultSkin`: the skin of a model.
    Skin,
    /// The text of a script.
    Script(&'a str),
}

impl Usual<'_> {
    const SKIN: &str = "{
        { map $diffuse\n rgbgen lightingDiffuse
        if #BLEND
        blendfunc blend
        endif
        }
        { map $loweroverlay\n rgbgen bottomcolor\n blendfunc gl_src_alpha gl_one\n }
        { map $upperoverlay\n rgbgen topcolor\n blendfunc gl_src_alpha gl_one\n }
        { map $fullbright\n blendfunc add\n }
    }";

    /// The material that draws `name` so.
    fn material(self, name: &str, setting: Setting<'_>) -> Material {
        let script = match self {
            Self::Skin => Self::SKIN,
            Self::Script(script) => script,
        };
        Material::of_script(name, script, setting)
    }
}

/// The text of a setting, for the scripts that ask for one.
pub(crate) type Setting<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Material {
    /// How far a portal is seen when no script says.
    const PORTAL_DISTANCE: f32 = 256.0;
    /// `textures/common/clip` and the like draw nothing.
    const NOTHING: [&str; 3] = [
        "textures/common/clip",
        "textures/common/nodraw",
        "common/nodraw",
    ];

    fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            portal_distance: Self::PORTAL_DISTANCE,
            ..Self::default()
        }
    }

    /// The name before the first `#` that is not its first letter.
    #[must_use]
    pub(crate) fn clean_name(&self) -> &str {
        without_arguments(&self.name)
    }

    /// `Shader_Finish`: settles what the script has left open.
    fn finish(&mut self) {
        if self.program.is_some() {
            if self.passes.is_empty() {
                self.passes.push(Pass {
                    blend: self.program_blend,
                    color: ColorFrom::Unsaid,
                    ..Pass::of_diffuse()
                });
            }
            let color = self.color_of_program();
            for pass in &mut self.passes {
                if pass.color == ColorFrom::Unsaid {
                    pass.color = color;
                }
            }
        }
        if self.passes.is_empty() {
            match (self.sort, self.kind) {
                (Sort::Portal, _) | (_, Kind::Nothing | Kind::Sky | Kind::Fog) => {}
                (_, Kind::Surface) => self.passes.push(Pass::of_diffuse()),
            }
        }
        if self.name.eq_ignore_ascii_case("flareShader")
            || Self::NOTHING.contains(&self.name.as_str())
        {
            self.kind = Kind::Nothing;
        }
        if self.passes.is_empty() && self.sort == Sort::Unsaid {
            self.sort = Sort::Additive;
            return;
        }
        let shows_screen = matches!(
            self.passes.first(),
            Some(Pass {
                source: Source::Screen,
                ..
            })
        );
        if self.sort == Sort::Unsaid && shows_screen {
            self.sort = Sort::Nearest;
        }
        if self.sort == Sort::Unsaid && self.offset.is_some_and(|offset| offset > 0.0) {
            self.sort = Sort::Decal;
        }
        self.light_by_vertex();

        let whole = |pass: &Pass| pass.blend.is_none() && pass.channels == Channels::default();
        let replacing = self.passes.iter().position(whole);
        if self.sort == Sort::Unsaid {
            self.sort = match replacing.and_then(|first| self.passes.get(first)) {
                Some(pass) if pass.test != AlphaTest::All => Sort::SeeThrough,
                Some(_) => Sort::Opaque,
                None => self.sort_of_blended(),
            };
        }
        if replacing.is_some()
            && !self.depth_said
            && self.kind != Kind::Sky
            && let Some(first) = self.passes.first_mut()
        {
            first.write = DepthWrite::Writes;
        }
    }

    /// What the GLSL of this material multiplies its image by. Nuclide's `unlit` has nothing of the
    /// kind, and every other is taken to be lit.
    fn color_of_program(&self) -> ColorFrom {
        match self.program.as_deref().map(without_arguments) {
            Some("unlit") => ColorFrom::White,
            Some(_) | None => ColorFrom::Vertex,
        }
    }

    /// When a material is drawn whose passes all mix with what is there.
    fn sort_of_blended(&self) -> Sort {
        let tests = |pass: &Pass| pass.test != AlphaTest::All;
        let replaces = |pass: &Pass| {
            !tests(pass)
                && pass.channels == Channels::default()
                && pass.blend == Some(Blend::OPAQUE)
        };
        if self.passes.iter().any(replaces) {
            Sort::Opaque
        } else if self.passes.iter().any(tests) {
            Sort::SeeThrough
        } else if self.passes.first().and_then(|pass| pass.blend) == Some(Blend::ADD) {
            Sort::Additive
        } else {
            Sort::Blend
        }
    }

    /// Takes the passes of the map's light out, since only the map's own surfaces have it: the
    /// light is then that of the corners.
    fn light_by_vertex(&mut self) {
        let is_light = |pass: &Pass| pass.source == Source::Lightmap;
        let Some(light) = self.passes.iter().position(is_light) else {
            return;
        };
        if self.program.is_some() {
            return;
        }
        if let Some(pass) = self.passes.get_mut(light)
            && pass.color == ColorFrom::White
        {
            pass.source = Source::Image(ImageUse::new(ImageUse::WHITE));
            pass.color = ColorFrom::Vertex;
            return;
        }
        let is_lit = |pass: &Pass| pass.color == ColorFrom::Vertex;
        let lit = self.passes.iter().position(is_lit);
        let kept = match lit {
            Some(lit) => self.passes.swap_remove(lit),
            None if self.passes.len() == 1 => Pass {
                source: Source::Image(ImageUse::new(ImageUse::WHITE)),
                ..self.passes.swap_remove(light)
            },
            None => {
                self.passes.remove(light);
                let still = self.passes.iter().position(|pass| pass.moves.is_empty());
                self.passes.swap_remove(still.unwrap_or(0))
            }
        };
        self.passes = vec![Pass {
            color: ColorFrom::Vertex,
            alpha: AlphaFrom::Opaque,
            blend: None,
            write: DepthWrite::Writes,
            ..kept
        }];
        self.depth_said = true;
        if lit.is_some() {
            self.sort = Sort::Opaque;
        }
    }
}

/// `name` before its arguments, which a `#` starts.
fn without_arguments(name: &str) -> &str {
    let start = name.char_indices().skip(1).find(|(_, c)| *c == '#');
    start.map_or(name, |(at, _)| name.get(..at).unwrap_or(name))
}

/// `Com_FloatArgument`: the number of the argument `key` in `name`, 1 for one without a number and
/// 0 for none.
fn argument(name: &str, key: &str) -> f32 {
    for given in name.split('#').skip(1) {
        let (word, value) = given
            .split_once('=')
            .map_or((given, None), |(word, value)| (word, Some(value)));
        if word.eq_ignore_ascii_case(key) {
            return value.map_or(1.0, number);
        }
    }
    0.0
}

/// `atof`.
fn number(text: &str) -> f32 {
    double_to_float(atof(text.as_bytes()))
}

#[cfg(test)]
mod tests;
