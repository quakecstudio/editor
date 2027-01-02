// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, Shader_ReadShader, Shader_ReadShaderTerms, Shader_Conditional_Read, Shader_EvaluateCondition, Shader_Parsetok, Shader_ParseFloat, Shader_ParseVector, Shader_ParseFunc, Shader_SetImageFlags, Shader_Cull, Shader_DeformVertexes, Shader_SurfaceParm, Shader_Sort, Shader_DP_Sort, Shader_PolygonOffset, Shader_SLProgramName

//! Reads the script of a material (FTEMAT-3).

use qs_bytes::integer::strtoll;
use qs_units::Vec3;

use super::words::{Comma, Within, Words};
use super::{
    Alpha, Deform, Filter, Hidden, ImageUse, Kind, Made, Material, Setting, Shape, Sort, Wave,
    Wrap, argument, number,
};

/// Whose script it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialect {
    #[default]
    Quake3,
    /// `SPF_DOOM3`: no conditions, and other names for the engine's own images.
    Doom3,
}

/// The name before a key of a game's or an engine's own, which the key must be of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    /// Quake III's, which take no name before them.
    Quake3,
    Fte,
    DarkPlaces,
    Doom3,
    AlienArena,
    /// A tool that makes maps, which no key here is of.
    Tool,
}

impl Owner {
    const NAMES: [(&str, Self); 7] = [
        ("fte", Self::Fte),
        ("dp", Self::DarkPlaces),
        ("doom3", Self::Doom3),
        ("rscript", Self::AlienArena),
        ("qer_", Self::Tool),
        ("q3map_", Self::Tool),
        ("vmap_", Self::Tool),
    ];

    /// `key` without the owner's name before it, and that owner.
    pub(super) fn split(key: &str) -> (&str, Option<Self>) {
        let key = key.strip_prefix('_').unwrap_or(key);
        for (name, owner) in Self::NAMES {
            if let Some(rest) = strip_name(key, name.trim_end_matches('_'))
                && (!name.ends_with('_') || rest.starts_with('_'))
            {
                return (rest.strip_prefix('_').unwrap_or(rest), Some(owner));
            }
        }
        (key, None)
    }
}

/// `text` behind `name`, in either case.
fn strip_name<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let start = text.get(..name.len())?;
    start
        .eq_ignore_ascii_case(name)
        .then(|| text.get(name.len()..))
        .flatten()
}

/// What an `if` does with the lines behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Branch {
    Read,
    /// No condition has been true yet.
    Skipped,
    /// One has been.
    Done,
}

/// An `if` that has no `endif` yet.
#[derive(Clone, Copy, Debug)]
struct Level {
    branch: Branch,
    /// Whether an `else` may follow.
    takes_else: bool,
}

/// The `if`s round a line.
#[derive(Clone, Debug, Default)]
pub(super) struct Conditions(Vec<Level>);

impl Conditions {
    /// `countof(cond->level)`, less the one that is no `if`.
    const DEPTH: usize = 7;

    fn reads(&self) -> bool {
        self.0.iter().all(|level| level.branch == Branch::Read)
    }
}

/// A script being read.
pub(super) struct Reader<'a> {
    pub(super) words: Words<'a>,
    pub(super) setting: Setting<'a>,
    dialect: Dialect,
    pub(super) material: Material,
}

impl Material {
    /// `Shader_ReadShader`: the material `name` by the script that starts at `words`, behind its
    /// `{`.
    pub(super) fn read(
        name: &str,
        (words, dialect): (Words<'_>, Dialect),
        setting: Setting<'_>,
    ) -> Self {
        let mut reader = Reader {
            words,
            setting,
            dialect,
            material: Self::named(name),
        };
        let mut conditions = Conditions::default();
        while reader.read_line(&mut conditions) {}
        let mut material = reader.material;
        material.finish();
        material
    }

    /// `Shader_DefaultScript`: the material `name` by `script`.
    #[must_use]
    pub(crate) fn of_script(name: &str, script: &str, setting: Setting<'_>) -> Self {
        let mut words = Words::new(script.as_bytes(), 0);
        let start = words;
        if words.next(Within::TheText, Comma::Ends) != "{" {
            words = start;
        }
        Self::read(name, (words, Dialect::default()), setting)
    }
}

impl Reader<'_> {
    /// Reads a line, or a pass. `false` at the end of the material.
    fn read_line(&mut self, conditions: &mut Conditions) -> bool {
        if self.words.is_over() {
            return false;
        }
        let word = self.words.next(Within::TheText, Comma::Ends);
        if word.is_empty() || self.read_condition(conditions, &word) {
            return true;
        }
        if word.starts_with('}') {
            return false;
        }
        if word.starts_with('{') {
            self.read_pass();
            return true;
        }
        let (key, owner) = Owner::split(&word);
        self.read_key(&key.to_ascii_lowercase(), owner);
        !self.words.at_close()
    }

    /// `Shader_Conditional_Read`: whether `word` starts a line of a condition, or one that a
    /// condition leaves out.
    pub(super) fn read_condition(&mut self, conditions: &mut Conditions, word: &str) -> bool {
        match self.dialect {
            Dialect::Quake3 => {}
            Dialect::Doom3 => return false,
        }
        match word.to_ascii_lowercase().as_str() {
            "if" => {
                if conditions.0.len() >= Conditions::DEPTH {
                    self.words.end();
                    return true;
                }
                let branch = self.branch();
                conditions.0.push(Level {
                    branch,
                    takes_else: true,
                });
            }
            "elif" => match conditions.0.last().copied() {
                Some(Level {
                    branch,
                    takes_else: true,
                }) => {
                    let next = self.branch();
                    let next = match branch {
                        Branch::Read | Branch::Done => Branch::Done,
                        Branch::Skipped => next,
                    };
                    if let Some(level) = conditions.0.last_mut() {
                        level.branch = next;
                    }
                }
                Some(_) | None => self.words.end(),
            },
            "else" => match conditions.0.last_mut() {
                Some(level) if level.takes_else => {
                    level.branch = match level.branch {
                        Branch::Read | Branch::Done => Branch::Done,
                        Branch::Skipped => Branch::Read,
                    };
                    level.takes_else = false;
                }
                Some(_) | None => self.words.end(),
            },
            "endif" => {
                if conditions.0.pop().is_none() {
                    self.words.end();
                }
            }
            _ if conditions.reads() => return false,
            _ => self.words.skip_line(),
        }
        true
    }

    fn branch(&mut self) -> Branch {
        if self.condition() {
            Branch::Read
        } else {
            Branch::Skipped
        }
    }

    /// `Shader_EvaluateCondition`.
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEMAT-3.4: a condition compares the numbers themselves"
    )]
    pub(super) fn condition(&mut self) -> bool {
        let mut next = || self.words.next(Within::TheLine, Comma::Belongs);
        let mut word = next();
        let mut wanted = true;
        if let Some(rest) = word.strip_prefix('!') {
            wanted = false;
            word = if rest.is_empty() {
                next()
            } else {
                rest.to_owned()
            };
        }
        let left = self.known(&word);
        let mut next = || self.words.next(Within::TheLine, Comma::Belongs);
        let mut word = if word.is_empty() { word } else { next() };
        let holds = if word.is_empty() {
            wanted == (left != 0.0)
        } else {
            let how = word;
            word = next();
            let right = number(&word);
            match how.as_str() {
                "!=" => left != right,
                "==" => left == right,
                "<" => left < right,
                "<=" => left <= right,
                ">" => left > right,
                ">=" => left >= right,
                _ => false,
            }
        };
        if !word.is_empty() {
            word = next();
        }
        match word.as_str() {
            "&&" => self.condition() && holds,
            "||" => self.condition() || holds,
            _ => holds,
        }
    }

    /// The value of `word` in a condition: a number, an argument of the material's name, something
    /// that the renderer has, or a setting (FTEMAT-3.4).
    fn known(&self, word: &str) -> f32 {
        /// `maxTextureSize` and the like: the least that wgpu's devices have.
        const TEXTURE_SIZE: f32 = 8192.0;
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            return number(word);
        }
        let word = word.strip_prefix('$').unwrap_or(word);
        if let Some(key) = word.strip_prefix('#') {
            return f32::from(u8::from(argument(&self.material.name, key) != 0.0));
        }
        match word.to_ascii_lowercase().as_str() {
            "lightmap" => {
                let bright = self.setting_value("r_fullbright").unwrap_or(0.0);
                f32::from(u8::from(bright == 0.0))
            }
            "diffuse" | "texturecubemap" => 1.0,
            "maxtexturesize" | "maxtexturecubemapsize" => TEXTURE_SIZE,
            "haveprogram" => f32::from(u8::from(self.material.program.is_some())),
            "lpp" | "deluxmap" | "deluxe" | "softwarebanding" | "unmaskedsky" | "normalmap"
            | "vulkan" | "opengl" | "d3d8" | "d3d9" | "d3d11" | "gles" | "nofixed" | "glsl"
            | "hlsl" | "programs" | "specular" | "fullbright" | "topoverlay" | "loweroverlay"
            | "maxtextureunits" | "deluxemaps" | "portalmaps" => 0.0,
            _ => self.setting_value(word).unwrap_or(0.0),
        }
    }

    fn setting_value(&self, name: &str) -> Option<f32> {
        (self.setting)(name).map(|text| number(&text))
    }

    /// `Shader_ParseFloat`: the next number of the line, or `otherwise`.
    pub(super) fn float(&mut self, otherwise: f32) -> f32 {
        let word = self.words.word();
        if let Some(key) = word.strip_prefix("$#") {
            return argument(&self.material.name, key);
        }
        if let Some(text) = word.strip_prefix('$').and_then(self.setting) {
            return if text.is_empty() {
                otherwise
            } else {
                number(&text)
            };
        }
        if word.is_empty() {
            otherwise
        } else {
            number(&word)
        }
    }

    pub(super) fn floats<const N: usize>(&mut self) -> [f32; N] {
        core::array::from_fn(|_| self.float(0.0))
    }

    /// `Shader_ParseVector`.
    pub(super) fn vector(&mut self) -> Vec3 {
        let start = self.words;
        let word = self.words.key();
        let Some(setting) = word.strip_prefix('$') else {
            self.words = start;
            return vector_of(&mut self.words, 0.0);
        };
        match (self.setting)(setting) {
            Some(text) => {
                let mut words = Words::new(text.as_bytes(), 0);
                // A setting of one number is the same three times.
                vector_of(&mut words, f32::NAN)
            }
            None => Vec3::splat(1.0),
        }
    }

    /// `Shader_ParseFunc`.
    pub(super) fn wave(&mut self) -> Wave {
        /// What each number is of a wave that FTE does not know.
        const UNKNOWN: f32 = 255.0;
        let shape = match self.words.key().as_str() {
            "sin" => Some(Shape::Sine),
            "triangle" => Some(Shape::Triangle),
            "square" => Some(Shape::Square),
            "sawtooth" => Some(Shape::Sawtooth),
            "inversesawtooth" => Some(Shape::InverseSawtooth),
            "noise" => Some(Shape::Noise),
            _ => None,
        };
        let [base, size, phase, rate] = self.floats();
        match shape {
            Some(shape) => Wave {
                shape,
                base,
                size,
                phase,
                rate,
            },
            None => Wave {
                shape: Shape::Sine,
                base: UNKNOWN,
                size: UNKNOWN,
                phase: UNKNOWN,
                rate: UNKNOWN,
            },
        }
    }

    /// `Shader_SetImageFlags`: the image that `word` names, with what is said before its name.
    pub(super) fn image(&self, word: &str, wrap: Wrap) -> ImageUse {
        let mut image = ImageUse {
            wrap,
            ..ImageUse::default()
        };
        let mut name = word;
        loop {
            let rest = |known: &str| strip_name(name, known);
            if let Some(rest) = rest("$rt:") {
                name = rest;
                image.made = Made::ByDrawing;
                image.wrap = Wrap::Clamp;
                if image.filter == Filter::Usual {
                    image.filter = Filter::Linear;
                }
            } else if let Some(rest) = rest("$clamp:") {
                name = rest;
                image.wrap = Wrap::Clamp;
            } else if let Some(rest) = rest("$premul:") {
                name = rest;
                image.alpha = Alpha::Multiplied;
            } else if let Some(rest) = rest("$cube:") {
                name = rest;
                image.made = Made::OfSides;
            } else if let Some(rest) = rest("$nearest:") {
                name = rest;
                image.filter = Filter::Nearest;
            } else if let Some(rest) = rest("$linear:") {
                name = rest;
                image.filter = Filter::Linear;
            } else if let Some(rest) = ["$2d:", "$srgb:", "$nosrgb:", "$palettize:"]
                .into_iter()
                .find_map(rest)
            {
                name = rest;
            } else {
                break;
            }
        }
        image.name = match (self.dialect, name.to_ascii_lowercase().as_str()) {
            (Dialect::Doom3, "_default" | "_white") => ImageUse::WHITE.to_owned(),
            (Dialect::Doom3, "_black") => ImageUse::BLACK.to_owned(),
            (Dialect::Doom3 | Dialect::Quake3, _) => name.to_owned(),
        };
        image
    }

    fn next_image(&mut self) -> Option<ImageUse> {
        let word = self.words.word();
        (!word.is_empty()).then(|| self.image(&word, Wrap::Repeat))
    }

    /// Reads the line of `key`, of `owner` when a name was before it (FTEMAT-3.5).
    fn read_key(&mut self, key: &str, owner: Option<Owner>) {
        let is_of = |known: Owner| owner.is_none_or(|owner| owner == known);
        match key {
            "cull" if is_of(Owner::Quake3) => {
                self.material.hidden = match self.words.key().as_str() {
                    "disable" | "none" | "twosided" => Hidden::Neither,
                    "back" | "backside" | "backsided" => Hidden::Front,
                    _ => Hidden::Back,
                };
            }
            "skyparms" if is_of(Owner::Quake3) => {
                self.material.kind = Kind::Sky;
                self.material.sort = Sort::Sky;
                self.words.skip_line();
            }
            // How thick the fog is and its colour change nothing here (FTEMAT-6.2).
            "fogparms" if is_of(Owner::Quake3) => {
                if self.material.kind == Kind::Surface {
                    self.material.kind = Kind::Fog;
                }
                self.words.skip_line();
            }
            "surfaceparm" if is_of(Owner::Quake3) => match self.words.key().as_str() {
                "nodraw" | "nodraw2" => self.material.kind = Kind::Nothing,
                "sky" if self.material.kind == Kind::Surface => self.material.kind = Kind::Sky,
                _ => {}
            },
            "polygonoffset" if is_of(Owner::Quake3) => {
                self.material.offset = Some(self.float(1.0));
            }
            // The rest of what the macro says changes nothing: FTE reads only its first line.
            "decal_macro" if owner.is_none() => self.material.offset = Some(1.0),
            "sort" if is_of(Owner::Quake3) => {
                self.material.sort = Sort::said(&self.words.key());
            }
            "transparentsort" if is_of(Owner::DarkPlaces) => match self.words.key().as_str() {
                "sky" => self.material.sort = Sort::Sky,
                "hud" => self.material.sort = Sort::Nearest,
                _ => {}
            },
            "portal" if is_of(Owner::Quake3) => self.material.sort = Sort::Portal,
            "camera" if is_of(Owner::DarkPlaces) => self.material.sort = Sort::Portal,
            "deferredlight" if is_of(Owner::Fte) => self.material.sort = Sort::DeferredLight,
            "deformvertexes" if is_of(Owner::Quake3) => self.read_deform(),
            "diffusemap" if is_of(Owner::Fte) || is_of(Owner::Doom3) => {
                self.material.images.diffuse = self.next_image();
            }
            "fullbrightmap" if is_of(Owner::Fte) => {
                self.material.images.fullbright = self.next_image();
            }
            "uppermap" if is_of(Owner::Fte) => self.material.images.shirt = self.next_image(),
            "lowermap" if is_of(Owner::Fte) => self.material.images.trousers = self.next_image(),
            "program" | "glslprogram" if is_of(Owner::Fte) => {
                self.material.program = Some(self.program());
            }
            // Those for Direct3D have a program of their own.
            "hlslprogram" | "hlsl11program" if is_of(Owner::Fte) => {
                self.program();
            }
            "progblendfunc" if is_of(Owner::Fte) => self.read_program_blend(),
            _ => self.words.skip_line(),
        }
    }

    /// `Shader_SLProgramName`: goes past the program that the script has, or gives the name of one.
    pub(super) fn program(&mut self) -> String {
        if self.words.skip_program() {
            String::new()
        } else {
            self.words.next(Within::TheLine, Comma::Belongs)
        }
    }

    /// `Shader_DeformVertexes`.
    fn read_deform(&mut self) {
        /// `SHADER_DEFORM_MAX`.
        const MOST: usize = 8;
        if self.material.deforms.len() >= MOST {
            return;
        }
        let deform = match self.words.key().as_str() {
            "wave" => {
                let length = self.float(0.0);
                let spread = if length == 0.0 { 0.0 } else { 1.0 / length };
                Deform::Wave {
                    spread,
                    wave: self.wave(),
                }
            }
            "bulge" => Deform::Bulge(self.vector()),
            "move" => Deform::Move {
                way: self.vector(),
                wave: self.wave(),
            },
            "autosprite" => Deform::Sprite,
            "autosprite2" => Deform::Beam,
            _ => return,
        };
        self.material.deforms.push(deform);
    }
}

impl Sort {
    /// Quake III's numbers.
    const NUMBERED: [Self; 17] = [
        Self::Unsaid,
        Self::Portal,
        Self::Sky,
        Self::Opaque,
        Self::Decal,
        Self::SeeThrough,
        Self::Banner,
        Self::Underwater,
        Self::Underwater,
        Self::Blend,
        Self::Additive,
        Self::Additive,
        Self::Additive,
        Self::Additive,
        Self::Additive,
        Self::Nearest,
        Self::Nearest,
    ];

    /// `Shader_Sort`: the one that a script names, or gives by number.
    fn said(word: &str) -> Self {
        match word {
            "ripple" => Self::Ripple,
            "deferredlight" => Self::DeferredLight,
            "portal" => Self::Portal,
            "sky" => Self::Sky,
            "opaque" => Self::Opaque,
            "decal" | "litdecal" => Self::Decal,
            "seethrough" => Self::SeeThrough,
            "unlitdecal" => Self::UnlitDecal,
            "banner" => Self::Banner,
            "underwater" => Self::Underwater,
            "blend" => Self::Blend,
            "additive" => Self::Additive,
            "nearest" => Self::Nearest,
            _ => {
                let (number, _) = strtoll(word.as_bytes());
                let place = usize::try_from(number).ok();
                let said = place.and_then(|place| Self::NUMBERED.get(place));
                said.copied().unwrap_or_default()
            }
        }
    }
}

/// `Shader_ParseVector` behind the setting's name: three numbers, with or without brackets, or a
/// colour as `0xRRGGBB`. A number that is not there is `otherwise`, or the one before it when that
/// is no number.
fn vector_of(words: &mut Words<'_>, otherwise: f32) -> Vec3 {
    const HEX: u32 = 16;
    let mut word = words.key();
    let mut in_brackets = false;
    if let Some(rest) = word.strip_prefix('(') {
        in_brackets = true;
        word = if rest.is_empty() {
            words.key()
        } else {
            rest.to_owned()
        };
    }
    if let Some(digits) = word.strip_prefix("0x") {
        let color = u32::from_str_radix(digits, HEX).unwrap_or(0);
        let [_, red, green, blue] = color.to_be_bytes();
        let part = |byte: u8| f32::from(byte) / f32::from(crate::CHANNEL_MAX);
        return Vec3::new(part(red), part(green), part(blue));
    }
    let first = number(&word);
    let mut next = |before: f32| {
        let word = words.key();
        if word.is_empty() {
            return if otherwise.is_nan() {
                before
            } else {
                otherwise
            };
        }
        // `atof` reads as far as a `)` behind the number.
        if word.ends_with(')') {
            in_brackets = false;
        }
        number(&word)
    };
    let second = next(first);
    let third = next(second);
    if in_brackets {
        words.key();
    }
    Vec3::new(first, second, third)
}
