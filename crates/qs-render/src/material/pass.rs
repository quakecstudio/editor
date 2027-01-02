// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_Readpass, Shader_BeginPass, Shader_EndPass, Shaderpass_MapGen, Shaderpass_Map, Shaderpass_AnimMap_Flag, Shaderpass_ClampMap, Shaderpass_VideoMap, Shaderpass_RGBGen, Shaderpass_AlphaGen, Shaderpass_AlphaShift, Shader_BlendFactor, Shaderpass_BlendFunc, Shaderpass_AlphaFunc, Shaderpass_DepthFunc, Shaderpass_TcMod, Shaderpass_Scale, Shaderpass_Scroll, Shaderpass_TcGen, Shaderpass_TexGen, Shaderpass_CubeMap, Shaderpass_CoD_NextBundle, Shaderpass_CoD_Requires, Shaderpass_DefineMap, Shaderpass_QF_Material, Shader_ProgBlendFunc

//! Reads the passes of a material (FTEMAT-4).

use super::reader::{Conditions, Owner, Reader};
use super::words::{Comma, Within};
use super::{
    AlphaFrom, AlphaTest, Blend, ColorFrom, DepthTest, DepthWrite, Factor, ImageUse, Made, Moved,
    Pass, PlaceFrom, Shape, Source, Wave, Wrap, number,
};

/// `stagetype`: what a pass of Doom 3's is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Ambient,
    /// Its image is the material's own.
    Diffuse,
    /// It is for light that is not drawn here.
    Unlit,
}

/// Whether a pass is of the material when it has been read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fate {
    #[default]
    Kept,
    Dropped,
}

/// Which image a pass has of several that it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shown {
    #[default]
    Last,
    /// The others are more images for the program of the pass.
    First,
}

/// A pass being read.
#[derive(Clone, Debug, Default)]
struct Draft {
    pass: Pass,
    /// What `nextbundle` starts, each multiplied with what is before it.
    bundles: Vec<Pass>,
    shown: Shown,
    /// `None` while the script says neither.
    place: Option<PlaceFrom>,
    alpha: Option<AlphaFrom>,
    stage: Stage,
    fate: Fate,
    /// Whether a word of it says that the material's depth is settled.
    depth: DepthWrite,
}

impl Pass {
    /// `SHADER_PASS_MAX`.
    const MOST: usize = 16;
    /// `SHADER_MAX_TC_MODS`.
    const MOST_MOVES: usize = 8;
    /// `SHADER_MAX_ANIMFRAMES`.
    const MOST_FRAMES: usize = 16;

    /// This bundle as a pass over `first`, whose image it is multiplied with. `None` when `first` is
    /// mixed with what is there in a way that a pass over it cannot follow.
    fn over(self, first: &Self) -> Option<Self> {
        let depth = match first.blend {
            None | Some(Blend::OPAQUE) => DepthTest::Equal,
            // It hides nothing, so there is no depth of its own to find.
            Some(Blend::FILTER | Blend::FILTER_OF_SOURCE) => first.depth,
            Some(_) => return None,
        };
        Some(Self { depth, ..self })
    }
}

impl Reader<'_> {
    /// `Shader_Readpass`: reads a pass, behind its `{`.
    pub(super) fn read_pass(&mut self) {
        let mut draft = Draft::default();
        if self.material.passes.is_empty() {
            draft.pass.blend = self.material.program_blend;
        }
        let mut conditions = Conditions::default();
        while !self.words.is_over() {
            let word = self.words.next(Within::TheText, Comma::Ends);
            if word.is_empty() || self.read_condition(&mut conditions, &word) {
                continue;
            }
            if word.starts_with('}') {
                break;
            }
            if word.starts_with('{') {
                self.skip_braces();
                continue;
            }
            let (key, owner) = Owner::split(&word);
            self.read_pass_key(&mut draft, &key.to_ascii_lowercase(), owner);
            if self.words.at_close() {
                break;
            }
        }
        self.end_pass(draft);
    }

    /// Goes past what is in the braces that have opened.
    fn skip_braces(&mut self) {
        let mut depth = 1_usize;
        while depth > 0 {
            let word = self.words.next(Within::TheText, Comma::Ends);
            match word.chars().next() {
                None => return,
                Some('{') => depth = depth.saturating_add(1),
                Some('}') => depth = depth.saturating_sub(1),
                Some(_) => {}
            }
        }
    }

    /// `Shader_EndPass`: settles what the pass leaves open, and takes it in.
    fn end_pass(&mut self, draft: Draft) {
        let Draft {
            mut pass,
            bundles,
            shown: _,
            place,
            alpha,
            stage,
            fate,
            depth,
        } = draft;
        let bundles = bundles.into_iter().filter_map(|bundle| bundle.over(&pass));
        let bundles: Vec<_> = bundles.collect();
        let count = self.material.passes.len().saturating_add(bundles.len());
        let is_full = count >= Pass::MOST;
        if fate == Fate::Dropped || stage == Stage::Unlit || is_full {
            return;
        }
        if let (Stage::Diffuse, Source::Image(image)) = (stage, &pass.source) {
            self.material.images.diffuse = Some(image.clone());
        }
        pass.place = place.unwrap_or_default();
        pass.alpha = alpha.unwrap_or_default();
        if pass.blend == Some(Blend::OPAQUE) {
            pass.write = DepthWrite::Writes;
        }
        if depth == DepthWrite::Writes || pass.write == DepthWrite::Writes {
            self.material.depth_said = true;
        }
        self.material.passes.push(pass);
        self.material.passes.extend(bundles);
    }

    /// Reads the line of `key` in a pass (FTEMAT-4.2).
    fn read_pass_key(&mut self, draft: &mut Draft, key: &str, owner: Option<Owner>) {
        let is_of = |known: Owner| owner.is_none_or(|owner| owner == known);
        match key {
            "rgbgen" if is_of(Owner::Quake3) => self.read_color(draft),
            "alphagen" if is_of(Owner::Quake3) => self.read_alpha(draft),
            "blendfunc" if is_of(Owner::Quake3) => self.read_blend(draft),
            "blend" if is_of(Owner::Doom3) => self.read_blend(draft),
            "depthfunc" if is_of(Owner::Quake3) => {
                draft.pass.depth = match self.words.key().as_str() {
                    "equal" => DepthTest::Equal,
                    "less" => DepthTest::Closer,
                    "greater" => DepthTest::Further,
                    _ => DepthTest::AsCloseOrCloser,
                };
            }
            "depthwrite" if is_of(Owner::Quake3) => {
                draft.depth = DepthWrite::Writes;
                draft.pass.write = DepthWrite::Writes;
            }
            "nodepthtest" if is_of(Owner::Quake3) => {
                draft.depth = DepthWrite::Writes;
                draft.pass.depth = DepthTest::Always;
            }
            "nodepth" if is_of(Owner::Quake3) => draft.depth = DepthWrite::Writes,
            "alphafunc" if is_of(Owner::Quake3) => {
                draft.pass.test = match self.words.key().as_str() {
                    "gt0" => AlphaTest::Above0,
                    "lt128" => AlphaTest::Below128,
                    "ge128" => AlphaTest::From128,
                    _ => AlphaTest::All,
                };
            }
            "tcmod" if is_of(Owner::Quake3) => self.read_move(draft),
            "tcgen" if is_of(Owner::Quake3) => self.read_place(draft),
            "texgen" if owner.is_none() => self.read_place(draft),
            "detail" if is_of(Owner::Quake3) => {}
            "map" if is_of(Owner::Quake3) => self.read_map(draft),
            "clampmap" if is_of(Owner::Quake3) => {
                let word = self.words.word();
                let image = self.image(&word, Wrap::Clamp);
                draft.show(Source::said(image));
            }
            "animmap" if is_of(Owner::Quake3) => self.read_frames(draft, Wrap::Repeat),
            "videomap" if is_of(Owner::Quake3) => {
                self.words.word();
                draft.pass.source = Source::Diffuse;
                draft.pass.color = ColorFrom::Constant(<[f32; 3]>::default());
            }
            "envmap" | "nolightmap" | "scale" | "scroll" | "alphashift" | "alphamask"
                if is_of(Owner::AlienArena) =>
            {
                self.read_alien_arenas(draft, key);
            }
            "program" if is_of(Owner::Fte) => {
                draft.shown = Shown::First;
                self.words.next(Within::TheLine, Comma::Belongs);
            }
            "maskcolor" | "maskred" | "maskgreen" | "maskblue" | "maskalpha" | "alphatest"
            | "texgen" | "cubemap" | "cameracubemap" | "red" | "green" | "blue" | "alpha"
                if is_of(Owner::Doom3) =>
            {
                self.read_doom3s(draft, key);
            }
            _ if owner.is_none() => self.read_others(draft, key),
            _ => self.words.skip_line(),
        }
    }

    /// The keys of Alien Arena's `.rscript` files.
    fn read_alien_arenas(&mut self, draft: &mut Draft, key: &str) {
        match key {
            "envmap" => draft.place = Some(PlaceFrom::Environment),
            "nolightmap" => draft.pass.color = ColorFrom::White,
            "alphamask" => draft.pass.test = AlphaTest::From128,
            "alphashift" => {
                let [speed, least, most] = self.floats();
                draft.alpha = Some(AlphaFrom::Wave(Wave {
                    shape: Shape::Sine,
                    base: least + (most - least) / 2.0,
                    size: (most - least) / 2.0,
                    phase: 0.0,
                    rate: 1.0 / speed,
                }));
            }
            "scale" => {
                let across = self.scale();
                self.words.skip_comma();
                let down = self.scale();
                draft.add_move(Moved::Scaled([across, down]));
            }
            // A scroll is only taken when each of its numbers is said to be `static`.
            _ => {
                if self.words.key() != "static" {
                    return;
                }
                let across = self.float(0.0);
                if self.words.key() != "static" {
                    return;
                }
                let down = self.float(0.0);
                draft.add_move(Moved::Scrolled([across, down]));
            }
        }
    }

    /// A number that `static` may be before.
    fn scale(&mut self) -> f32 {
        let word = self.words.key();
        if word == "static" {
            self.float(0.0)
        } else {
            number(&word)
        }
    }

    /// The keys of Doom 3's.
    fn read_doom3s(&mut self, draft: &mut Draft, key: &str) {
        /// The one value that FTE knows of `alphatest`.
        const HALF: f32 = 0.5;
        let [red, green, blue, alpha] = &mut draft.pass.channels.0;
        match key {
            "maskcolor" => (*red, *green, *blue) = (false, false, false),
            "maskred" => *red = false,
            "maskgreen" => *green = false,
            "maskblue" => *blue = false,
            "maskalpha" => *alpha = false,
            "alphatest" => {
                #[expect(
                    clippy::float_cmp_const,
                    reason = "spec FTEMAT-4.2: FTE knows this one value alone"
                )]
                let is_half = self.float(0.0) == HALF;
                if is_half {
                    draft.pass.test = AlphaTest::From128;
                }
            }
            "texgen" => match self.words.key().as_str() {
                "normal" => draft.place = Some(PlaceFrom::Normal),
                "skybox" => draft.place = Some(PlaceFrom::View),
                "wobblesky" => {
                    let _speeds: [f32; 3] = self.floats();
                }
                _ => {}
            },
            "cubemap" | "cameracubemap" => self.read_cube(draft),
            "alpha" => draft.alpha = Some(AlphaFrom::Constant(self.float(0.0))),
            channel => {
                let mut color = match draft.pass.color {
                    ColorFrom::Constant(color) => color,
                    _ => <[f32; 3]>::default(),
                };
                let [red, green, blue] = &mut color;
                let part = match channel {
                    "red" => red,
                    "green" => green,
                    _ => blue,
                };
                *part = self.float(0.0);
                draft.pass.color = ColorFrom::Constant(color);
            }
        }
    }

    /// The keys of Return to Castle Wolfenstein, Warsow and Call of Duty.
    fn read_others(&mut self, draft: &mut Draft, key: &str) {
        match key {
            // `gl_load24bit` is on, and `gl_compress` is off, unless a player changes them.
            "map32" | "mapnocomp" => self.read_map(draft),
            "animnocompmap" => self.read_frames(draft, Wrap::Repeat),
            "animclampmap" => self.read_frames(draft, Wrap::Clamp),
            "surroundmap" => self.read_cube(draft),
            "nextbundle" => {
                draft.bundles.push(Pass {
                    blend: Some(Blend::FILTER),
                    ..Pass::default()
                });
            }
            "material" => {
                let word = self.words.word();
                self.words.skip_line();
                if !word.is_empty() && word != "-" {
                    self.material.images.diffuse = Some(self.image(&word, Wrap::Repeat));
                }
                draft.show(Source::Diffuse);
                draft.pass.color = ColorFrom::Vertex;
                draft.shown = Shown::First;
            }
            "requires" => {
                if !self.condition() {
                    draft.fate = Fate::Dropped;
                }
            }
            "texenvcombine" | "nvregcombiners" | "atifragmentshader" => {
                self.words.next(Within::TheText, Comma::Ends);
                self.skip_braces();
                draft.fate = Fate::Dropped;
            }
            _ => self.words.skip_line(),
        }
    }

    fn read_cube(&mut self, draft: &mut Draft) {
        let name = self.words.key();
        draft.place.get_or_insert(PlaceFrom::View);
        draft.pass.source = Source::Image(ImageUse {
            made: Made::OfSides,
            ..ImageUse::new(&name)
        });
    }

    /// `Shaderpass_Map`.
    fn read_map(&mut self, draft: &mut Draft) {
        let mut word = self.words.word();
        if ["clamp", "clampx", "clampy"]
            .iter()
            .any(|wrap| word.eq_ignore_ascii_case(wrap))
        {
            word = self.words.word();
        }
        let image = self.image(&word, Wrap::Repeat);
        let name = image.name.clone();
        let source = Source::said(image);
        let place = if let Some(bundle) = draft.bundles.last_mut() {
            bundle.place = source.usual_place();
            bundle.source = source;
            bundle.place
        } else if draft.shown == Shown::Last || draft.pass.source == Source::Missing {
            draft.show(source)
        } else {
            return;
        };
        self.name_images(&name, place);
    }

    /// The first image that the script names without a `$`, and that lies as it does on the model,
    /// gives its name to the others of the skin.
    fn name_images(&mut self, name: &str, place: PlaceFrom) {
        if place == PlaceFrom::Texture && !name.is_empty() && !name.starts_with('$') {
            let images = &mut self.material.images;
            images.named.get_or_insert_with(|| name.to_owned());
        }
    }

    /// `Shaderpass_AnimMap_Flag`.
    fn read_frames(&mut self, draft: &mut Draft, wrap: Wrap) {
        let place = *draft.place.get_or_insert(PlaceFrom::Texture);
        let rate = self.float(0.0);
        let mut images = Vec::new();
        loop {
            let word = self.words.key();
            if word.is_empty() {
                break;
            }
            if images.len() < Pass::MOST_FRAMES {
                images.push(self.image(&word, wrap));
            }
        }
        if let Some(first) = images.first() {
            self.name_images(&first.name, place);
        }
        draft.pass.source = Source::Frames { rate, images };
    }

    /// `Shaderpass_RGBGen`.
    fn read_color(&mut self, draft: &mut Draft) {
        draft.pass.color = match self.words.key().as_str() {
            "identitylighting" | "identity" => ColorFrom::White,
            "wave" => ColorFrom::Wave(self.wave()),
            "entity" => ColorFrom::Entity,
            "oneminusentity" => ColorFrom::EntityInverted,
            "vertex" => {
                draft.alpha.get_or_insert(AlphaFrom::Vertex);
                ColorFrom::Vertex
            }
            "exactvertex" => ColorFrom::Vertex,
            "oneminusvertex" => ColorFrom::VertexInverted,
            "lightingdiffuse" => ColorFrom::Lighting,
            "entitylighting" => ColorFrom::EntityLighting,
            "const" | "constant" | "constlighting" | "srgb" | "srgbconst" => {
                ColorFrom::Constant(self.vector().into())
            }
            "topcolor" => ColorFrom::Shirt,
            "bottomcolor" => ColorFrom::Trousers,
            _ => return,
        };
    }

    /// `Shaderpass_AlphaGen`.
    fn read_alpha(&mut self, draft: &mut Draft) {
        draft.alpha = Some(match self.words.key().as_str() {
            "portal" => {
                let usual = super::Material::PORTAL_DISTANCE;
                let distance = self.float(usual);
                self.material.portal_distance = if distance == 0.0 { usual } else { distance };
                AlphaFrom::Portal
            }
            "vertex" => AlphaFrom::Vertex,
            "entity" => AlphaFrom::Entity,
            "wave" => AlphaFrom::Wave(self.wave()),
            "lightingspecular" => AlphaFrom::Specular,
            "const" | "constant" => AlphaFrom::Constant(self.float(0.0).abs()),
            _ => return,
        });
    }

    /// `Shaderpass_BlendFunc`.
    fn read_blend(&mut self, draft: &mut Draft) {
        draft.stage = Stage::Ambient;
        draft.pass.blend = None;
        let word = self.words.key();
        match word.as_str() {
            "bumpmap" | "specularmap" => draft.stage = Stage::Unlit,
            "diffusemap" => draft.stage = Stage::Diffuse,
            _ => draft.pass.blend = self.blend(&word),
        }
    }

    /// `Shader_ProgBlendFunc`: how the program of the material mixes, which is how its first pass
    /// does.
    pub(super) fn read_program_blend(&mut self) {
        if self.material.program.is_none() {
            return;
        }
        let word = self.words.key();
        let blend = self.blend(&word);
        match self.material.passes.first_mut() {
            Some(pass) => pass.blend = blend,
            None => self.material.program_blend = blend,
        }
    }

    fn blend(&mut self, word: &str) -> Option<Blend> {
        Some(match word {
            "blend" => Blend::ALPHA,
            "premul" => Blend::MULTIPLIED,
            "filter" => Blend::FILTER,
            "add" => Blend::ADD,
            "replace" => return None,
            _ => {
                let source = Factor::said(word).filter(|factor| {
                    !matches!(factor, Factor::SourceColor | Factor::LessSourceColor)
                });
                let mut word = self.words.key();
                if word.starts_with(',') {
                    word = self.words.key();
                }
                let target = Factor::said(&word).filter(|factor| {
                    !matches!(factor, Factor::TargetColor | Factor::LessTargetColor)
                });
                Blend::of(source.unwrap_or(Factor::One), target.unwrap_or(Factor::One))
            }
        })
    }

    /// `Shaderpass_TcMod`.
    fn read_move(&mut self, draft: &mut Draft) {
        if draft.pass.moves.len() >= Pass::MOST_MOVES {
            return;
        }
        let moved = match self.words.key().as_str() {
            "rotate" => {
                let turns = -self.float(0.0) / crate::FULL_TURN;
                if turns == 0.0 {
                    return;
                }
                Moved::Turned(turns)
            }
            "scale" => Moved::Scaled(self.floats()),
            "scroll" => Moved::Scrolled(self.floats()),
            "stretch" => Moved::Stretched(self.wave()),
            "transform" => Moved::Transformed(self.floats()),
            "turb" => Moved::Stirred(self.floats()),
            "page" => Moved::Paged(self.floats()),
            _ => return,
        };
        draft.add_move(moved);
    }

    /// `Shaderpass_TcGen`.
    fn read_place(&mut self, draft: &mut Draft) {
        draft.place = Some(match self.words.key().as_str() {
            "base" => PlaceFrom::Texture,
            "lightmap" => PlaceFrom::Lightmap,
            "environment" | "fireriseenv" => PlaceFrom::Environment,
            "vector" => PlaceFrom::Vectors([self.vector(), self.vector()]),
            "normal" => PlaceFrom::Normal,
            "skybox" => PlaceFrom::View,
            _ => return,
        });
    }
}

impl Source {
    /// `Shaderpass_MapGen`: what `image` names.
    fn said(image: ImageUse) -> Self {
        match image.name.to_ascii_lowercase().as_str() {
            "$lightmap" => Self::Lightmap,
            "$diffuse" | "$paletted" => Self::Diffuse,
            "$fullbright" => Self::Fullbright,
            "$upperoverlay" => Self::Shirt,
            "$loweroverlay" => Self::Trousers,
            "$currentrender" => Self::Screen,
            "$sourcecolour" => Self::ViewImage,
            "" | "$deluxmap" | "$normalmap" | "$specular" | "$reflectcube" | "$reflectmask"
            | "$displacement" | "$shadowmap" | "$lightcubemap" | "$sourcecube" | "$sourcedepth"
            | "$reflection" | "$refraction" | "$refractiondepth" | "$ripplemap" | "$null" => {
                Self::Missing
            }
            name if name.starts_with("$gbuffer") => Self::Missing,
            _ => Self::Image(image),
        }
    }

    /// Where the corners are on it when a pass does not say.
    fn usual_place(&self) -> PlaceFrom {
        if *self == Self::Lightmap {
            PlaceFrom::Lightmap
        } else {
            PlaceFrom::Texture
        }
    }
}

impl Draft {
    /// Gives the pass the image `source`, and says where its corners are on it.
    fn show(&mut self, source: Source) -> PlaceFrom {
        let place = *self.place.get_or_insert_with(|| source.usual_place());
        self.pass.source = source;
        place
    }

    fn add_move(&mut self, moved: Moved) {
        if self.pass.moves.len() < Pass::MOST_MOVES {
            self.pass.moves.push(moved);
        }
    }
}

impl Factor {
    /// `Shader_BlendFactor`: the factor that a script names.
    fn said(name: &str) -> Option<Self> {
        Some(match name.strip_prefix("gl_").unwrap_or(name) {
            "zero" => Self::Zero,
            "one" => Self::One,
            "src_color" => Self::SourceColor,
            "one_minus_src_color" => Self::LessSourceColor,
            "src_alpha" => Self::SourceAlpha,
            "one_minus_src_alpha" => Self::LessSourceAlpha,
            "dst_color" => Self::TargetColor,
            "one_minus_dst_color" => Self::LessTargetColor,
            "dst_alpha" => Self::TargetAlpha,
            "one_minus_dst_alpha" => Self::LessTargetAlpha,
            _ => return None,
        })
    }
}
