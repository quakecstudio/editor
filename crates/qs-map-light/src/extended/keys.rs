// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2016 Eric Wasylishen
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/settings.cc, find_setting, set_setting, parseInternal, parse
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/entdata.cc, get, set, parse, EntData_Write
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, worldspawn_keys, modelinfo_t, FixupGlobalSettings
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/entities.cc, light_t

//! The keys the extended dialect reads (LIGHT-9): an entity's pairs as ericw-tools keeps them,
//! each setting's value and whether the map set it, and the settings of the world, of a light
//! and of a brush model.

use qs_map::cnum::c_strtod;

use crate::extended::math::vec_from_mangle;
use crate::extended::options::{Arity, LightOptions, LightSettings, OptionError};
use crate::{AXES, LightWarning, Limit, Vec3, to_f32};

pub(crate) use crate::entities::FULL;
/// A colour whose channels are all at most this is a fraction of full (LIGHT-9.6).
const FRACTION_MAX: f32 = 1.0;
/// White.
pub(crate) const WHITE: Vec3 = Vec3::splat(FULL);
/// `DEFAULTLIGHTLEVEL` (LIGHT-10.1).
pub(crate) const DEFAULT_LIGHT: f32 = 300.0;
/// `CHANNEL_MASK_DEFAULT`: the channel every light and model is on unless told otherwise.
pub(crate) const CHANNEL_DEFAULT: i32 = 1;
/// `INVALID_LIGHTSTYLE` less one: the highest style a light may ask for (LIGHT-9.13).
const MAX_STYLE: i32 = 65534;
/// The numbers of a `light` value with a colour before it.
const LIGHT_WITH_COLOUR: usize = 4;

/// `_anglescale`, which `-arghradcompat` halves.
const ANGLESCALE_KEY: &[u8] = b"_anglescale";
/// Half.
const HALF: f64 = 0.5;

/// An entity's keys and values in the order read, each key once unless renamed onto another
/// (`entdict_t`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dict {
    pairs: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Dict {
    /// `entdict_t::get`: the value of `key`, empty when it has none.
    pub(crate) fn get(&self, key: &[u8]) -> &[u8] {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map_or(&[], |(_, v)| v.as_slice())
    }

    /// `entdict_t::set`: the value of `key` replaced where it is, or the pair added last.
    pub(crate) fn set(&mut self, key: &[u8], value: Vec<u8>) {
        if let Some(pair) = self.pairs.iter_mut().find(|(k, _)| k == key) {
            pair.1 = value;
        } else {
            self.pairs.push((key.to_vec(), value));
        }
    }

    /// `EntData_Write` of one entity: `{`, each pair quoted on a line of its own, `}`.
    pub(crate) fn write_plain(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"{\n");
        for (key, value) in &self.pairs {
            out.push(b'"');
            out.extend_from_slice(key);
            out.extend_from_slice(b"\" \"");
            out.extend_from_slice(value);
            out.extend_from_slice(b"\"\n");
        }
        out.extend_from_slice(b"}\n");
    }

    /// `entdict_t::remove`.
    pub(crate) fn remove(&mut self, key: &[u8]) {
        self.pairs.retain(|(k, _)| k != key);
    }

    /// `entdict_t::rename`: the pair of `from` taken out and added last as `to`'s, beside any
    /// pair `to` already has (LIGHT-10.12).
    pub(crate) fn rename(&mut self, from: &[u8], to: &[u8]) {
        if let Some(at) = self.pairs.iter().position(|(k, _)| k == from) {
            let (_, value) = self.pairs.remove(at);
            self.pairs.push((to.to_vec(), value));
        }
    }

    /// `LoadEntities` under `-arghradcompat`: a light's Arghrad keys renamed to ericw-tools',
    /// and `_anglescale` halved from Arghrad's 0 to 2 into 0 to 1, written as `std::to_string`
    /// writes a `float` (LIGHT-10.12).
    pub(crate) fn arghrad_keys(&mut self) {
        self.rename(b"_falloff", b"delay");
        self.rename(b"_distance", b"_falloff");
        self.rename(b"_fade", b"wait");
        self.rename(b"_angfade", b"_anglescale");
        self.rename(b"_angwait", b"_anglescale");
        if self.pairs.iter().any(|(k, _)| k == ANGLESCALE_KEY) {
            let halved = (f64::from(self.float(ANGLESCALE_KEY)) * HALF).clamp(0.0, 1.0);
            self.set(
                ANGLESCALE_KEY,
                format!("{:.6}", to_f32(halved)).into_bytes(),
            );
        }
    }

    /// The pairs, in order.
    pub(crate) fn pairs(&self) -> &[(Vec<u8>, Vec<u8>)] {
        &self.pairs
    }

    /// `entdict_t::get_int`: `atoi` of the value, 0 with none.
    pub(crate) fn int(&self, key: &[u8]) -> i32 {
        Value(self.get(key)).atoi()
    }

    /// `entdict_t::get_float`: `atof` of the value.
    pub(crate) fn float(&self, key: &[u8]) -> f32 {
        to_f32(c_strtod(self.get(key)).0)
    }

    /// `entdict_t::get_vector`: the numbers `sscanf("%f %f %f")` converts, the rest 0.
    pub(crate) fn vector(&self, key: &[u8]) -> Vec3 {
        let mut out = [0.0; AXES];
        let mut rest = self.get(key);
        for slot in &mut out {
            let (number, used) = c_strtod(rest);
            if used == 0 {
                break;
            }
            *slot = to_f32(number);
            rest = rest.get(used..).unwrap_or_default();
        }
        Vec3::from(out)
    }

    /// `EntData_Write`: the entity's lines between braces, its pairs in order (LIGHT-8.6).
    pub(crate) fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"{\n");
        for (key, value) in &self.pairs {
            out.push(b'"');
            out.extend_from_slice(key);
            out.extend_from_slice(b"\" \"");
            out.extend_from_slice(value);
            out.extend_from_slice(b"\"\n");
        }
        out.extend_from_slice(b"}\n");
    }
}

/// A key's value, read as ericw-tools' settings parse it: token by token, each a run of bytes
/// between white space (LIGHT-9.17).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Value<'a>(pub(crate) &'a [u8]);

impl<'a> Value<'a> {
    pub(crate) fn tokens(self) -> impl Iterator<Item = &'a [u8]> {
        self.0
            .split(u8::is_ascii_whitespace)
            .filter(|token| !token.is_empty())
    }

    /// A `setting_scalar`: the first token's number.
    pub(crate) fn scalar(self) -> Option<f32> {
        Self::number(self.tokens().next()?)
    }

    /// A `setting_int32`: `std::stoull` of the first token, cut to 32 bits, so that `-1` is -1.
    pub(crate) fn int(self) -> Option<i32> {
        let token = self.tokens().next()?;
        let (negative, digits) = match token {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            _ => (false, token),
        };
        let count = digits.iter().take_while(|c| c.is_ascii_digit()).count();
        if count == 0 {
            return None;
        }
        let total = Self::stoull(digits.get(..count)?)?;
        let signed = if negative {
            total.wrapping_neg()
        } else {
            total
        };
        Some(low_word(signed))
    }

    /// A `setting_bool`: `1` is on, `0` and `-1` off, and anything else, or nothing, on.
    pub(crate) fn flag(self) -> bool {
        !matches!(self.tokens().next(), Some(b"0" | b"-1"))
    }

    /// A `setting_vec3`: three tokens' numbers, none when one is missing or is no number.
    pub(crate) fn vec3(self) -> Option<Vec3> {
        let mut tokens = self.tokens();
        let mut out = [0.0; AXES];
        for slot in &mut out {
            *slot = Self::number(tokens.next()?)?;
        }
        Some(Vec3::from(out))
    }

    /// A `setting_color`: three numbers, scaled by 255 when each is 0 to 1 (LIGHT-9.6).
    fn colour(self) -> Option<Vec3> {
        self.vec3().map(colour_of)
    }

    /// A `setting_mangle`: up to three numbers, the rest 0, as a direction (LIGHT-14.2).
    fn mangle(self) -> Vec3 {
        let mut out = [0.0; AXES];
        for (slot, token) in out.iter_mut().zip(self.tokens()) {
            match Self::number(token) {
                Some(number) => *slot = number,
                None => break,
            }
        }
        vec_from_mangle(Vec3::from(out))
    }

    /// A `setting_string`: the first token.
    pub(crate) fn word(self) -> Option<Vec<u8>> {
        self.tokens().next().map(<[u8]>::to_vec)
    }
}

/// The low 32 bits of `value` as an `int`, as C's cast keeps them.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec LIGHT-9.17: ericw-tools casts std::stoull's value to int32_t"
)]
const fn low_word(value: u64) -> i32 {
    value as i32
}

/// `qv::normalize_color_format` (LIGHT-9.6).
pub(crate) fn colour_of(colour: Vec3) -> Vec3 {
    if colour
        .get()
        .iter()
        .all(|&c| (0.0..=FRACTION_MAX).contains(&c))
    {
        colour.map(|c| c * FULL)
    } else {
        colour
    }
}

/// Who gave a setting its value; a later one of no less weight replaces it (LIGHT-9.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    /// Nothing: the setting has its default.
    #[default]
    Default,
    /// Another setting, as a `light` of four numbers gives the colour.
    Implied,
    /// A key of the map.
    Map,
    /// The command line (`source::COMMANDLINE`), which outweighs the map.
    CommandLine,
}

/// What reading a value into a setting came to (`setting_error`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// The setting read it.
    Set,
    /// The value does not read as the setting's (`INVALID`).
    Invalid,
    /// No setting has the name (`MISSING`).
    Missing,
}

/// A setting: its value and who gave it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Setting<T> {
    value: T,
    source: Source,
}

impl<T: Clone> Setting<T> {
    /// A setting at its default.
    pub(crate) const fn new(value: T) -> Self {
        Self {
            value,
            source: Source::Default,
        }
    }

    /// Its value.
    pub(crate) fn get(&self) -> T {
        self.value.clone()
    }

    /// Whether anything but its default gave its value (`is_changed`).
    pub(crate) fn is_changed(&self) -> bool {
        self.source != Source::Default
    }

    /// `set_value`: the value from `source`, unless a weightier source gave the one it has.
    pub(crate) fn set(&mut self, value: T, source: Source) {
        if source >= self.source {
            self.value = value;
            self.source = source;
        }
    }

    /// Who gave its value.
    pub(crate) const fn source(&self) -> Source {
        self.source
    }

    /// The value a key of the map gives, when it reads as one; whether it did.
    fn read(&mut self, value: Option<T>) -> bool {
        self.read_as(Source::Map, value) == Read::Set
    }

    /// The value `source` gives, when it reads as one.
    pub(crate) fn read_as(&mut self, source: Source, value: Option<T>) -> Read {
        match value {
            Some(value) => {
                self.set(value, source);
                Read::Set
            }
            None => Read::Invalid,
        }
    }
}

impl<T: Copy + PartialOrd + core::fmt::Display> Setting<T> {
    /// `setting_numeric::set_value`: the value `source` gives held between `low` and `high`,
    /// with ericw-tools' warning in `notes` when it is outside them (LIGHT-9.13).
    pub(crate) fn read_bounded(
        &mut self,
        source: Source,
        value: Option<T>,
        (name, low, high): (&str, T, T),
        notes: &mut Vec<LightWarning>,
    ) -> Read {
        let Some(value) = value else {
            return Read::Invalid;
        };
        let limit = if value < low {
            Some((Limit::Minimum, low))
        } else if value > high {
            Some((Limit::Maximum, high))
        } else {
            None
        };
        let held = match limit {
            Some((limit, bound)) => {
                notes.push(LightWarning::OutOfRange {
                    name: name.to_owned(),
                    value: value.to_string(),
                    limit,
                    bound: bound.to_string(),
                });
                bound
            }
            None => value,
        };
        self.read_as(source, Some(held))
    }
}

impl Setting<f32> {
    /// Whether the value is not 0, as C makes a `float` a `bool`.
    pub(crate) fn is_nonzero(self) -> bool {
        self.value != 0.0
    }

    /// Whether the value is over 0 (`boolValue`).
    pub(crate) fn is_on(self) -> bool {
        self.value > 0.0
    }
}

/// A key without its leading underscores, as `find_setting` strips them (LIGHT-9.1).
fn bare(key: &[u8]) -> &[u8] {
    let underscores = key.iter().take_while(|&&c| c == b'_').count();
    key.get(underscores..).unwrap_or_default()
}

/// How a light's brightness falls with distance, `delay` (LIGHT-10.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Formula {
    /// `LF_LINEAR`, 0: the light less the distance.
    #[default]
    Linear,
    /// `LF_INVERSE`, 1.
    Inverse,
    /// `LF_INVERSE2`, 2.
    Inverse2,
    /// `LF_INFINITE`, 3: the same at any distance.
    Infinite,
    /// `LF_LOCALMIN`, 4: a minimum light within sight of the entity.
    LocalMin,
    /// `LF_INVERSE2A`, 5.
    Inverse2A,
    /// A number that names no formula: the light is put out (LIGHT-10.3).
    Unknown,
}

impl Formula {
    /// `setting_enum::parse`: a formula by its name or its number.
    fn parse(value: Value<'_>) -> Option<Self> {
        let token = value.tokens().next()?;
        Some(match token {
            b"linear" => Self::Linear,
            b"inverse" => Self::Inverse,
            b"inverse2" => Self::Inverse2,
            b"infinite" => Self::Infinite,
            b"localmin" => Self::LocalMin,
            b"inverse2a" => Self::Inverse2A,
            _ => match Value(token).int()? {
                0 => Self::Linear,
                1 => Self::Inverse,
                2 => Self::Inverse2,
                3 => Self::Infinite,
                4 => Self::LocalMin,
                5 => Self::Inverse2A,
                _ => Self::Unknown,
            },
        })
    }
}

/// Whether dirt applies: `dirt` of a light or model, 1, -1 or neither (LIGHT-9.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Dirt {
    /// Neither: as the world says.
    #[default]
    World,
    /// 1.
    On,
    /// -1.
    Off,
}

impl Dirt {
    #[expect(
        clippy::float_cmp,
        reason = "spec LIGHT-9.5: ericw-tools compares the dirt value with exactly 1 and -1"
    )]
    pub(crate) fn of(value: f32) -> Self {
        if value == 1.0 {
            Self::On
        } else if value == -1.0 {
            Self::Off
        } else {
            Self::World
        }
    }
}

/// The world's settings, `worldspawn_keys` (LIGHT-9.14).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct World {
    /// The size of a luxel in texels, `_lightmap_scale`, 16 with none (LIGHT-12.9).
    pub(crate) luxel: f32,
    pub(crate) scaledist: Setting<f32>,
    pub(crate) rangescale: Setting<f32>,
    pub(crate) anglescale: Setting<f32>,
    pub(crate) gamma: Setting<f32>,
    pub(crate) addminlight: Setting<bool>,
    pub(crate) minlight: Setting<f32>,
    pub(crate) maxlight: Setting<f32>,
    pub(crate) minlight_color: Setting<Vec3>,
    pub(crate) spotlight_auto_falloff: Setting<bool>,
    pub(crate) style_start: Setting<i32>,
    pub(crate) style_max: Setting<i32>,
    pub(crate) dirt: Setting<bool>,
    pub(crate) dirtmode: Setting<f32>,
    pub(crate) dirtdepth: Setting<f32>,
    pub(crate) dirtscale: Setting<f32>,
    pub(crate) dirtgain: Setting<f32>,
    pub(crate) dirtangle: Setting<f32>,
    pub(crate) minlight_dirt: Setting<bool>,
    pub(crate) minlight_mottle: Setting<f32>,
    pub(crate) surflightscale: Setting<f32>,
    pub(crate) surflightskyscale: Setting<f32>,
    pub(crate) surflightskydist: Setting<f32>,
    pub(crate) surflightsubdivision: Setting<f32>,
    pub(crate) surflight_minlight_scale: Setting<f32>,
    pub(crate) surflight_atten: Setting<f32>,
    pub(crate) surflight_radiosity: Setting<i32>,
    pub(crate) sky_surface: Setting<Vec3>,
    pub(crate) phong: Setting<bool>,
    pub(crate) phong_angle: Setting<f32>,
    pub(crate) bounce: Setting<i32>,
    pub(crate) bouncestyled: Setting<bool>,
    pub(crate) bouncescale: Setting<f32>,
    pub(crate) bouncecolorscale: Setting<f32>,
    pub(crate) bounce_subdivision: Setting<f32>,
    pub(crate) sunlight: Setting<f32>,
    pub(crate) sunlight_color: Setting<Vec3>,
    pub(crate) sun2: Setting<f32>,
    pub(crate) sun2_color: Setting<Vec3>,
    pub(crate) sunlight2: Setting<f32>,
    pub(crate) sunlight2_color: Setting<Vec3>,
    pub(crate) sunlight3: Setting<f32>,
    pub(crate) sunlight3_color: Setting<Vec3>,
    pub(crate) sunlight_dirt: Setting<f32>,
    pub(crate) sunlight2_dirt: Setting<f32>,
    pub(crate) sunvec: Setting<Vec3>,
    pub(crate) sun2vec: Setting<Vec3>,
    pub(crate) sun_deviance: Setting<f32>,
    /// `light`'s own settings, which the worldspawn's keys reach too (LIGHT-9.12).
    pub(crate) light: LightSettings,
}

/// Straight down, the default of a sun's direction.
const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// The widest a setting with a top of 100 goes.
const HUNDRED: f32 = 100.0;
/// `LMSCALE_DEFAULT`: the size of a luxel in texels.
pub(crate) const DEFAULT_LUXEL: f32 = 16.0;
/// The most `_surflight_minlight_scale` is held to.
const MINLIGHT_SCALE_MAX: f32 = 510.0;
/// The first style ericw-tools gives a named light, and the first it does not.
const STYLE_START: i32 = 32;
const STYLE_MAX: i32 = 64;
/// `dirtdepth`, `dirtangle`, `bouncelightsubdivision` and `sunlight_penumbra`'s defaults and
/// bounds.
const DIRT_DEPTH: f32 = 128.0;
const DIRT_ANGLE: f32 = 88.0;
const RIGHT_ANGLE: f32 = 90.0;
const BOUNCE_SUBDIVISION: f32 = 64.0;
const BOUNCE_SUBDIVISION_MAX: f32 = 8192.0;
/// `surflightsubdivision`'s default and top.
const SURFLIGHT_SUBDIVISION: f32 = 16.0;
const SURFLIGHT_SUBDIVISION_MAX: f32 = 8192.0;
const HALF_TURN: f32 = 180.0;
/// `global_anglescale`'s default.
const ANGLESCALE: f32 = 0.5;
/// `range`'s default.
const RANGESCALE: f32 = 0.5;
/// The most bounces.
const BOUNCE_MAX: i32 = 100;

impl Default for World {
    fn default() -> Self {
        Self {
            luxel: DEFAULT_LUXEL,
            scaledist: Setting::new(1.0),
            rangescale: Setting::new(RANGESCALE),
            anglescale: Setting::new(ANGLESCALE),
            gamma: Setting::new(1.0),
            addminlight: Setting::new(false),
            minlight: Setting::new(0.0),
            maxlight: Setting::new(0.0),
            minlight_color: Setting::new(WHITE),
            spotlight_auto_falloff: Setting::new(false),
            style_start: Setting::new(STYLE_START),
            style_max: Setting::new(STYLE_MAX),
            dirt: Setting::new(false),
            dirtmode: Setting::new(0.0),
            dirtdepth: Setting::new(DIRT_DEPTH),
            dirtscale: Setting::new(1.0),
            dirtgain: Setting::new(1.0),
            dirtangle: Setting::new(DIRT_ANGLE),
            minlight_dirt: Setting::new(false),
            minlight_mottle: Setting::new(0.0),
            surflightscale: Setting::new(1.0),
            surflightskyscale: Setting::new(1.0),
            surflightskydist: Setting::new(0.0),
            surflightsubdivision: Setting::new(SURFLIGHT_SUBDIVISION),
            surflight_minlight_scale: Setting::new(1.0),
            surflight_atten: Setting::new(1.0),
            surflight_radiosity: Setting::new(0),
            sky_surface: Setting::new(Vec3::ZERO),
            phong: Setting::new(true),
            phong_angle: Setting::new(0.0),
            bounce: Setting::new(0),
            bouncestyled: Setting::new(false),
            bouncescale: Setting::new(1.0),
            bouncecolorscale: Setting::new(0.0),
            bounce_subdivision: Setting::new(BOUNCE_SUBDIVISION),
            sunlight: Setting::new(0.0),
            sunlight_color: Setting::new(WHITE),
            sun2: Setting::new(0.0),
            sun2_color: Setting::new(WHITE),
            sunlight2: Setting::new(0.0),
            sunlight2_color: Setting::new(WHITE),
            sunlight3: Setting::new(0.0),
            sunlight3_color: Setting::new(WHITE),
            sunlight_dirt: Setting::new(0.0),
            sunlight2_dirt: Setting::new(0.0),
            sunvec: Setting::new(DOWN),
            sun2vec: Setting::new(DOWN),
            sun_deviance: Setting::new(0.0),
            light: LightSettings::default(),
        }
    }
}

impl World {
    /// The world's settings: the command line's `options`, what they imply, then the
    /// worldspawn's keys, with `FixupGlobalSettings`'s side effects of `dirt` (LIGHT-9.14,
    /// LIGHT-9.5, LIGHT-9.12), and what reading them warned of, in order: values held to their
    /// bounds, and worldspawn keys whose values do not read.
    ///
    /// # Errors
    ///
    /// [`OptionError`] for a second debug mode, or `-debugneighbours` with no `-debugface`.
    pub(crate) fn read(
        dict: &Dict,
        options: &LightOptions,
    ) -> Result<(Self, Vec<LightWarning>), OptionError> {
        let mut world = Self::default();
        let mut notes = Vec::new();
        // LIGHT-9.12: the command line's settings outweigh the map's keys, whatever the order.
        for (name, value) in options.given() {
            world.set(name, Value(value), Source::CommandLine, &mut notes)?;
        }
        world.post_initialize(&mut notes)?;
        for (key, value) in dict.pairs() {
            if world.set(bare(key), Value(value), Source::Map, &mut notes)? == Read::Invalid {
                notes.push(LightWarning::InvalidWorldKey {
                    key: String::from_utf8_lossy(key).into_owned(),
                    value: String::from_utf8_lossy(value).into_owned(),
                });
            }
        }
        if world.dirt.get() {
            if !world.minlight_dirt.is_changed() {
                world.minlight_dirt.set(true, Source::Map);
            }
            if !world.sunlight_dirt.is_changed() {
                world.sunlight_dirt.set(1.0, Source::Map);
            }
            if !world.sunlight2_dirt.is_changed() {
                world.sunlight2_dirt.set(1.0, Source::Map);
            }
        }
        Ok((world, notes))
    }

    /// How many of the command line's tokens the world setting `name` takes, none when
    /// `name` is no world setting: the kind of its `setting_*` in `worldspawn_keys`
    /// (LIGHT-9.12).
    pub(crate) fn arity(name: &[u8]) -> Option<Arity> {
        Some(match name {
            b"addmin"
            | b"spotlightautofalloff"
            | b"dirt"
            | b"dirty"
            | b"minlight_dirt"
            | b"phong"
            | b"bouncestyled" => Arity::Flag,
            b"compilerstyle_start" | b"compilerstyle_max" | b"surflight_radiosity" | b"bounce" => {
                Arity::Whole
            }
            b"minlight_color" | b"mincolor" | b"sunlight_color" | b"sun_color" | b"sun2_color"
            | b"sunlight2_color" | b"sunlight_color2" | b"sunlight3_color" | b"sunlight_color3"
            | b"sky_surface" | b"sun_surface" => Arity::Vector,
            b"sunlight_mangle" | b"sun_mangle" | b"sun_angle" | b"sun2_mangle" => Arity::Mangle,
            b"dist"
            | b"range"
            | b"anglescale"
            | b"anglesense"
            | b"gamma"
            | b"light"
            | b"minlight"
            | b"maxlight"
            | b"dirtmode"
            | b"dirtdepth"
            | b"dirtscale"
            | b"dirtgain"
            | b"dirtangle"
            | b"minlight_mottle"
            | b"minlightMottle"
            | b"surflightscale"
            | b"surflightskyscale"
            | b"surflightskydist"
            | b"surflightsubdivision"
            | b"choplight"
            | b"surflight_minlight_scale"
            | b"surflight_atten"
            | b"phong_angle"
            | b"bouncescale"
            | b"bouncecolorscale"
            | b"bouncelightsubdivision"
            | b"sunlight"
            | b"sun_light"
            | b"sun2"
            | b"sunlight2"
            | b"sunlight3"
            | b"sunlight_dirt"
            | b"sunlight2_dirt"
            | b"sunlight_penumbra" => Arity::Scalar,
            _ => return None,
        })
    }

    /// One setting, the world's or `light`'s own, read from `value` at `source`'s weight
    /// (`set_setting`); a bounded one held to its bounds with a warning in `notes`.
    ///
    /// # Errors
    ///
    /// [`OptionError::TwoDebugModes`] for a second debug mode.
    pub(crate) fn set(
        &mut self,
        name: &[u8],
        value: Value<'_>,
        source: Source,
        notes: &mut Vec<LightWarning>,
    ) -> Result<Read, OptionError> {
        let flag = Some(value.flag());
        Ok(match name {
            b"dist" => {
                self.scaledist
                    .read_bounded(source, value.scalar(), ("dist", 0.0, HUNDRED), notes)
            }
            b"range" => {
                self.rangescale
                    .read_bounded(source, value.scalar(), ("range", 0.0, HUNDRED), notes)
            }
            b"anglescale" | b"anglesense" => self.anglescale.read_bounded(
                source,
                value.scalar(),
                ("anglescale", 0.0, 1.0),
                notes,
            ),
            b"gamma" => {
                self.gamma
                    .read_bounded(source, value.scalar(), ("gamma", 0.0, HUNDRED), notes)
            }
            b"addmin" => self.addminlight.read_as(source, flag),
            b"light" | b"minlight" => self.minlight.read_as(source, value.scalar()),
            b"minlight_mottle" | b"minlightMottle" => {
                self.minlight_mottle.read_as(source, value.scalar())
            }
            b"maxlight" => self.maxlight.read_as(source, value.scalar()),
            b"minlight_color" | b"mincolor" => self.minlight_color.read_as(source, value.colour()),
            b"spotlightautofalloff" => self.spotlight_auto_falloff.read_as(source, flag),
            b"compilerstyle_start" => self.style_start.read_as(source, value.int()),
            b"compilerstyle_max" => self.style_max.read_as(source, value.int()),
            b"dirt" | b"dirty" => self.dirt.read_as(source, flag),
            b"dirtmode" => self.dirtmode.read_as(source, value.scalar()),
            b"dirtdepth" => self.dirtdepth.read_bounded(
                source,
                value.scalar(),
                ("dirtdepth", 1.0, f32::INFINITY),
                notes,
            ),
            b"dirtscale" => self.dirtscale.read_bounded(
                source,
                value.scalar(),
                ("dirtscale", 0.0, HUNDRED),
                notes,
            ),
            b"dirtgain" => self.dirtgain.read_bounded(
                source,
                value.scalar(),
                ("dirtgain", 0.0, HUNDRED),
                notes,
            ),
            b"dirtangle" => self.dirtangle.read_bounded(
                source,
                value.scalar(),
                ("dirtangle", 1.0, RIGHT_ANGLE),
                notes,
            ),
            b"minlight_dirt" => self.minlight_dirt.read_as(source, flag),
            b"phong" => self.phong.read_as(source, flag),
            b"phong_angle" => self.phong_angle.read_as(source, value.scalar()),
            // `bounce` may be given with no number, which is 1.
            b"bounce" => self.bounce.read_bounded(
                source,
                Some(value.int().unwrap_or(1)),
                ("bounce", 0, BOUNCE_MAX),
                notes,
            ),
            b"bouncestyled" => self.bouncestyled.read_as(source, flag),
            b"bouncescale" => self.bouncescale.read_bounded(
                source,
                value.scalar(),
                ("bouncescale", 0.0, HUNDRED),
                notes,
            ),
            b"bouncecolorscale" => self.bouncecolorscale.read_bounded(
                source,
                value.scalar(),
                ("bouncecolorscale", 0.0, 1.0),
                notes,
            ),
            b"bouncelightsubdivision" => self.bounce_subdivision.read_bounded(
                source,
                value.scalar(),
                ("bouncelightsubdivision", 1.0, BOUNCE_SUBDIVISION_MAX),
                notes,
            ),
            b"surflightscale" => self.surflightscale.read_as(source, value.scalar()),
            b"surflightskyscale" => self.surflightskyscale.read_as(source, value.scalar()),
            b"surflightskydist" => self.surflightskydist.read_as(source, value.scalar()),
            b"surflightsubdivision" | b"choplight" => self.surflightsubdivision.read_bounded(
                source,
                value.scalar(),
                ("surflightsubdivision", 1.0, SURFLIGHT_SUBDIVISION_MAX),
                notes,
            ),
            b"surflight_minlight_scale" => self.surflight_minlight_scale.read_bounded(
                source,
                value.scalar(),
                ("surflight_minlight_scale", 0.0, MINLIGHT_SCALE_MAX),
                notes,
            ),
            b"surflight_atten" => self.surflight_atten.read_bounded(
                source,
                value.scalar(),
                ("surflight_atten", 0.0, f32::MAX),
                notes,
            ),
            b"sunlight" | b"sun_light" => self.sunlight.read_as(source, value.scalar()),
            b"sunlight_color" | b"sun_color" => self.sunlight_color.read_as(source, value.colour()),
            b"sun2" => self.sun2.read_as(source, value.scalar()),
            b"sun2_color" => self.sun2_color.read_as(source, value.colour()),
            b"sunlight2" => self.sunlight2.read_as(source, value.scalar()),
            b"sunlight2_color" | b"sunlight_color2" => {
                self.sunlight2_color.read_as(source, value.colour())
            }
            b"sunlight3" => self.sunlight3.read_as(source, value.scalar()),
            b"sunlight3_color" | b"sunlight_color3" => {
                self.sunlight3_color.read_as(source, value.colour())
            }
            b"sunlight_dirt" => self.sunlight_dirt.read_as(source, value.scalar()),
            b"sunlight2_dirt" => self.sunlight2_dirt.read_as(source, value.scalar()),
            b"sunlight_mangle" | b"sun_mangle" | b"sun_angle" => {
                self.sunvec.read_as(source, Some(value.mangle()))
            }
            b"sun2_mangle" => self.sun2vec.read_as(source, Some(value.mangle())),
            b"sunlight_penumbra" => self.sun_deviance.read_bounded(
                source,
                value.scalar(),
                ("sunlight_penumbra", 0.0, HALF_TURN),
                notes,
            ),
            b"sky_surface" | b"sun_surface" => self.sky_surface.read_as(source, value.colour()),
            b"surflight_radiosity" => self.surflight_radiosity.read_as(source, value.int()),
            _ => match core::str::from_utf8(name) {
                Ok(name) => self.light.set(name, value, source, notes)?,
                Err(_) => Read::Missing,
            },
        })
    }
}

/// A light entity's settings, `light_t` (LIGHT-10).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LightKeys {
    pub(crate) light: Setting<f32>,
    pub(crate) atten: Setting<f32>,
    pub(crate) formula: Setting<Formula>,
    pub(crate) spotangle: Setting<f32>,
    pub(crate) spotangle2: Setting<f32>,
    pub(crate) style: Setting<i32>,
    pub(crate) anglescale: Setting<f32>,
    pub(crate) dirtscale: Setting<f32>,
    pub(crate) dirtgain: Setting<f32>,
    pub(crate) dirt: Setting<f32>,
    pub(crate) deviance: Setting<f32>,
    pub(crate) samples: Setting<i32>,
    pub(crate) bouncescale: Setting<f32>,
    pub(crate) dirt_off_radius: Setting<f32>,
    pub(crate) dirt_on_radius: Setting<f32>,
    pub(crate) sun: Setting<bool>,
    pub(crate) sunlight2: Setting<bool>,
    pub(crate) surflight_minlight_scale: Setting<f32>,
    pub(crate) suntexture: Setting<Vec<u8>>,
    pub(crate) project_texture: Setting<Vec<u8>>,
    pub(crate) project_fov: Setting<f32>,
    pub(crate) project_mangle: Setting<Vec3>,
    pub(crate) sunlight3: Setting<bool>,
    pub(crate) falloff: Setting<f32>,
    pub(crate) bleed: Setting<bool>,
    pub(crate) origin: Setting<Vec3>,
    pub(crate) color: Setting<Vec3>,
    /// `mangle`'s three numbers as given, not yet a direction.
    pub(crate) mangle: Setting<Vec3>,
    pub(crate) nostaticlight: Setting<bool>,
    pub(crate) surflight_group: Setting<i32>,
    pub(crate) light_channel_mask: Setting<i32>,
    pub(crate) shadow_channel_mask: Setting<i32>,
    pub(crate) nonudge: Setting<bool>,
    pub(crate) switchableshadow_target: Setting<Vec<u8>>,
}

/// `angle`'s default: a spotlight's cone in degrees.
const SPOT_ANGLE: f32 = 40.0;
/// `samples`' default.
const SAMPLES: i32 = 16;

impl Default for LightKeys {
    fn default() -> Self {
        Self {
            light: Setting::new(DEFAULT_LIGHT),
            atten: Setting::new(1.0),
            formula: Setting::new(Formula::Linear),
            spotangle: Setting::new(SPOT_ANGLE),
            spotangle2: Setting::new(0.0),
            style: Setting::new(0),
            anglescale: Setting::new(-1.0),
            dirtscale: Setting::new(0.0),
            dirtgain: Setting::new(0.0),
            dirt: Setting::new(0.0),
            deviance: Setting::new(0.0),
            samples: Setting::new(SAMPLES),
            bouncescale: Setting::new(1.0),
            dirt_off_radius: Setting::new(0.0),
            dirt_on_radius: Setting::new(0.0),
            sun: Setting::new(false),
            sunlight2: Setting::new(false),
            surflight_minlight_scale: Setting::new(1.0),
            suntexture: Setting::new(Vec::new()),
            project_texture: Setting::new(Vec::new()),
            project_fov: Setting::new(DEFAULT_PROJECT_FOV),
            project_mangle: Setting::new(DEFAULT_PROJECT_MANGLE),
            sunlight3: Setting::new(false),
            falloff: Setting::new(0.0),
            bleed: Setting::new(false),
            origin: Setting::new(Vec3::ZERO),
            color: Setting::new(WHITE),
            mangle: Setting::new(Vec3::ZERO),
            nostaticlight: Setting::new(false),
            surflight_group: Setting::new(0),
            light_channel_mask: Setting::new(CHANNEL_DEFAULT),
            shadow_channel_mask: Setting::new(CHANNEL_DEFAULT),
            nonudge: Setting::new(false),
            switchableshadow_target: Setting::new(Vec::new()),
        }
    }
}

impl LightKeys {
    /// A light's settings from its entity's keys, in the keys' order, with a warning in
    /// `notes` for each value held to its bounds (LIGHT-10.1, LIGHT-9.13).
    pub(crate) fn read(dict: &Dict, notes: &mut Vec<LightWarning>) -> Self {
        let mut keys = Self::default();
        for (key, value) in dict.pairs() {
            keys.set(bare(key), Value(value), notes);
        }
        keys
    }

    /// `setting_light::parse`: one number is the brightness; four are a colour and the
    /// brightness; three are a colour, the brightness back at its default (LIGHT-10.1).
    fn set_light(&mut self, value: Value<'_>) {
        let mut numbers = [0.0; LIGHT_WITH_COLOUR];
        let mut count = 0_usize;
        for (slot, token) in numbers.iter_mut().zip(value.tokens()) {
            let Some(number) = Value::number(token) else {
                return;
            };
            *slot = number;
            count = count.saturating_add(1);
        }
        let [r, g, b, brightness] = numbers;
        match count {
            LIGHT_WITH_COLOUR => {
                self.color
                    .set(colour_of(Vec3::new(r, g, b)), Source::Implied);
                self.light.set(brightness, Source::Map);
            }
            AXES => {
                self.color
                    .set(colour_of(Vec3::new(r, g, b)), Source::Implied);
                self.light = Setting::new(DEFAULT_LIGHT);
            }
            1 => self.light.set(r, Source::Map),
            _ => {}
        }
    }

    fn set(&mut self, name: &[u8], value: Value<'_>, notes: &mut Vec<LightWarning>) {
        let source = Source::Map;
        match name {
            b"light" => self.set_light(value),
            b"wait" => {
                _ = self
                    .atten
                    .read_bounded(source, value.scalar(), ("wait", 0.0, f32::MAX), notes)
            }
            b"delay" => _ = self.formula.read(Formula::parse(value)),
            b"angle" => _ = self.spotangle.read(value.scalar()),
            b"softangle" => _ = self.spotangle2.read(value.scalar()),
            b"style" => {
                _ = self
                    .style
                    .read_bounded(source, value.int(), ("style", 0, MAX_STYLE), notes)
            }
            b"anglesense" | b"anglescale" => _ = self.anglescale.read(value.scalar()),
            b"dirtscale" => _ = self.dirtscale.read(value.scalar()),
            b"dirtgain" => _ = self.dirtgain.read(value.scalar()),
            b"dirt" => _ = self.dirt.read(value.scalar()),
            b"deviance" => _ = self.deviance.read(value.scalar()),
            b"samples" => {
                _ = self
                    .samples
                    .read_bounded(source, value.int(), ("samples", 0, i32::MAX), notes)
            }
            b"bouncescale" => _ = self.bouncescale.read(value.scalar()),
            b"dirt_off_radius" => _ = self.dirt_off_radius.read(value.scalar()),
            b"dirt_on_radius" => _ = self.dirt_on_radius.read(value.scalar()),
            b"sun" => _ = self.sun.read(Some(value.flag())),
            b"sunlight2" => _ = self.sunlight2.read(Some(value.flag())),
            b"suntexture" => _ = self.suntexture.read(value.word()),
            b"surflight_minlight_scale" => {
                _ = self.surflight_minlight_scale.read(value.scalar());
            }
            b"project_texture" => _ = self.project_texture.read(value.word()),
            b"project_fov" => _ = self.project_fov.read(value.scalar()),
            b"project_mangle" => _ = self.project_mangle.read(value.vec3()),
            b"sunlight3" => _ = self.sunlight3.read(Some(value.flag())),
            b"falloff" => {
                _ = self.falloff.read_bounded(
                    source,
                    value.scalar(),
                    ("falloff", 0.0, f32::MAX),
                    notes,
                )
            }
            b"bleed" => _ = self.bleed.read(Some(value.flag())),
            b"origin" => _ = self.origin.read(value.vec3()),
            b"color" => _ = self.color.read(value.colour()),
            b"mangle" => _ = self.mangle.read(value.vec3()),
            b"nostaticlight" => _ = self.nostaticlight.read(Some(value.flag())),
            b"surflight_group" => _ = self.surflight_group.read(value.int()),
            b"light_channel_mask" => _ = self.light_channel_mask.read(value.int()),
            b"shadow_channel_mask" => _ = self.shadow_channel_mask.read(value.int()),
            b"nonudge" => _ = self.nonudge.read(Some(value.flag())),
            b"switchableshadow_target" => _ = self.switchableshadow_target.read(value.word()),
            _ => {}
        }
    }

    /// Whether dirt applies to the light.
    pub(crate) fn dirt(&self) -> Dirt {
        Dirt::of(self.dirt.get())
    }
}

/// `projfov{this, "project_fov", 90.0f}` and `projangle{this, "project_mangle", 20, 0, 0}`.
const DEFAULT_PROJECT_FOV: f32 = 90.0;
const DEFAULT_PROJECT_MANGLE: Vec3 = Vec3::new(20.0, 0.0, 0.0);

/// A brush model's settings, `modelinfo_t` (LIGHT-9.7).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModelKeys {
    pub(crate) minlight: Setting<f32>,
    pub(crate) maxlight: Setting<f32>,
    pub(crate) shadow: Setting<f32>,
    pub(crate) shadowself: Setting<f32>,
    pub(crate) shadowworldonly: Setting<f32>,
    pub(crate) switchableshadow: Setting<f32>,
    pub(crate) switchshadstyle: Setting<i32>,
    pub(crate) dirt: Setting<f32>,
    pub(crate) phong: Setting<f32>,
    pub(crate) phong_angle: Setting<f32>,
    pub(crate) alpha: Setting<f32>,
    pub(crate) minlight_color: Setting<Vec3>,
    pub(crate) lightignore: Setting<bool>,
    pub(crate) lightcolorscale: Setting<f32>,
    pub(crate) object_channel_mask: Setting<i32>,
    pub(crate) autominlight: Setting<bool>,
    pub(crate) autominlight_target: Setting<Vec<u8>>,
    pub(crate) minlight_mottle: Setting<bool>,
}

impl Default for ModelKeys {
    fn default() -> Self {
        Self {
            minlight: Setting::new(0.0),
            maxlight: Setting::new(0.0),
            shadow: Setting::new(0.0),
            shadowself: Setting::new(0.0),
            shadowworldonly: Setting::new(0.0),
            switchableshadow: Setting::new(0.0),
            switchshadstyle: Setting::new(0),
            dirt: Setting::new(0.0),
            phong: Setting::new(0.0),
            phong_angle: Setting::new(0.0),
            alpha: Setting::new(1.0),
            minlight_color: Setting::new(WHITE),
            lightignore: Setting::new(false),
            lightcolorscale: Setting::new(1.0),
            object_channel_mask: Setting::new(CHANNEL_DEFAULT),
            autominlight: Setting::new(false),
            autominlight_target: Setting::new(Vec::new()),
            minlight_mottle: Setting::new(false),
        }
    }
}

/// `DEFAULT_PHONG_ANGLE`: the angle of a model with `_phong` and no `_phong_angle`.
pub(crate) const DEFAULT_PHONG_ANGLE: f32 = 89.0;

impl ModelKeys {
    /// A model's settings from its entity's keys (LIGHT-9.7).
    pub(crate) fn read(dict: &Dict) -> Self {
        let mut keys = Self::default();
        for (key, value) in dict.pairs() {
            keys.set(bare(key), Value(value));
        }
        keys
    }

    fn set(&mut self, name: &[u8], value: Value<'_>) {
        match name {
            b"minlight" => _ = self.minlight.read(value.scalar()),
            b"maxlight" => _ = self.maxlight.read(value.scalar()),
            b"shadow" => _ = self.shadow.read(value.scalar()),
            b"shadowself" | b"selfshadow" => _ = self.shadowself.read(value.scalar()),
            b"shadowworldonly" => _ = self.shadowworldonly.read(value.scalar()),
            b"switchableshadow" => _ = self.switchableshadow.read(value.scalar()),
            b"switchshadstyle" => _ = self.switchshadstyle.read(value.int()),
            b"dirt" => _ = self.dirt.read(value.scalar()),
            b"phong" => _ = self.phong.read(value.scalar()),
            b"phong_angle" => _ = self.phong_angle.read(value.scalar()),
            b"alpha" => _ = self.alpha.read(value.scalar()),
            b"minlight_color" | b"mincolor" => _ = self.minlight_color.read(value.colour()),
            b"lightignore" => _ = self.lightignore.read(Some(value.flag())),
            b"lightcolorscale" => _ = self.lightcolorscale.read(value.scalar()),
            b"object_channel_mask" => _ = self.object_channel_mask.read(value.int()),
            b"autominlight" => _ = self.autominlight.read(Some(value.flag())),
            b"autominlight_target" => _ = self.autominlight_target.read(value.word()),
            b"minlight_mottle" | b"minlightMottle" => {
                _ = self.minlight_mottle.read(Some(value.flag()));
            }
            _ => {}
        }
    }

    /// `getResolvedPhongAngle`: `_phong_angle`, or 89 with `_phong` over 0, or 0 (LIGHT-13.1).
    pub(crate) fn resolved_phong_angle(&self) -> f32 {
        let angle = self.phong_angle.get();
        if angle != 0.0 {
            angle
        } else if self.phong.is_on() {
            DEFAULT_PHONG_ANGLE
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    /// The world's settings from a worldspawn of `pairs`, with no command line.
    fn read_world(pairs: &[(&str, &str)]) -> (World, Vec<LightWarning>) {
        World::read(&dict(pairs), &LightOptions::default()).unwrap()
    }

    fn dict(pairs: &[(&str, &str)]) -> Dict {
        let mut dict = Dict::default();
        for (key, value) in pairs {
            dict.set(key.as_bytes(), value.as_bytes().to_vec());
        }
        dict
    }

    // spec LIGHT-9.1: a key names a setting with any leading underscores taken off.
    #[test]
    fn a_key_names_its_setting_with_or_without_underscores() {
        let world = read_world(&[("_sunlight", "200"), ("__dist", "2"), ("range", "1")]).0;
        assert_eq!(world.sunlight.get(), 200.0);
        assert_eq!(world.scaledist.get(), 2.0);
        assert_eq!(world.rangescale.get(), 1.0);
        assert!(world.sunlight.is_changed());
        assert!(!world.sunlight2.is_changed());
    }

    // spec LIGHT-9.17: a number is the start of the first token that converts; a flag is on
    // unless its token is 0 or -1.
    #[test]
    fn values_read_as_ericw_tools_settings_parse_them() {
        assert_eq!(Value(b" 12.5abc 4").scalar(), Some(12.5));
        assert_eq!(Value(b"abc").scalar(), None);
        assert_eq!(Value(b"").scalar(), None);
        assert_eq!(Value(b"-1").int(), Some(-1));
        assert_eq!(Value(b"+7x").int(), Some(7));
        assert_eq!(Value(b"x").int(), None);
        assert!(Value(b"1").flag());
        assert!(Value(b"2").flag());
        assert!(Value(b"").flag());
        assert!(!Value(b"0").flag());
        assert!(!Value(b"-1").flag());
        assert_eq!(Value(b"1 2").vec3(), None);
        assert_eq!(Value(b"1 2 3 4").vec3(), Some(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(Value(b"tex name").word(), Some(b"tex".to_vec()));
        assert_eq!(Value(b" 42").atoi(), 42);
        assert_eq!(Value(b"none").atoi(), 0);
    }

    // spec LIGHT-9.14: a world key whose value does not read is named with its value and
    // leaves the default; a value past a setting's bounds is held at them.
    // spec LIGHT-9.13: a value held to a bound is warned of by the setting's first name, in
    // the keys' order.
    #[test]
    fn a_world_key_that_does_not_read_is_reported_and_bounds_hold() {
        let (world, warned) = read_world(&[
            ("_sunlight", "bright"),
            ("_anglesense", "3"),
            ("_sunlight_penumbra", "400"),
            ("_dirtdepth", "0.5"),
            ("_bounce", ""),
            ("classname", "worldspawn"),
        ]);
        let range = |name: &str, value: &str, limit, bound: &str| LightWarning::OutOfRange {
            name: name.to_owned(),
            value: value.to_owned(),
            limit,
            bound: bound.to_owned(),
        };
        assert_eq!(
            warned,
            [
                LightWarning::InvalidWorldKey {
                    key: "_sunlight".to_owned(),
                    value: "bright".to_owned(),
                },
                range("anglescale", "3", Limit::Maximum, "1"),
                range("sunlight_penumbra", "400", Limit::Maximum, "180"),
                range("dirtdepth", "0.5", Limit::Minimum, "1"),
            ]
        );
        assert_eq!(
            warned.get(1).map(ToString::to_string).as_deref(),
            Some("WARNING: 'anglescale': 3 is greater than maximum value 1.")
        );
        assert_eq!(
            warned.get(3).map(ToString::to_string).as_deref(),
            Some("WARNING: 'dirtdepth': 0.5 is less than minimum value 1.")
        );
        assert_eq!(world.sunlight.get(), 0.0);
        assert_eq!(world.anglescale.get(), 1.0);
        assert_eq!(world.sun_deviance.get(), 180.0);
        assert_eq!(world.bounce.get(), 1, "bounce with no number is 1");
    }

    // spec LIGHT-9.5: dirt on the world turns dirt on for minimum light and both suns, unless
    // the map set them.
    #[test]
    fn world_dirt_implies_dirt_on_minlight_and_sunlight() {
        let (world, _) = read_world(&[("_dirt", "1"), ("_sunlight2_dirt", "-1")]);
        assert!(world.minlight_dirt.get());
        assert_eq!(world.sunlight_dirt.get(), 1.0);
        assert_eq!(world.sunlight2_dirt.get(), -1.0);
        let (plain, _) = read_world(&[]);
        assert!(!plain.minlight_dirt.get());
        assert_eq!(plain.sunlight_dirt.get(), 0.0);
    }

    // spec LIGHT-10.12: -arghradcompat renames a light's Arghrad keys in order, each renamed
    // pair added last beside any it lands on, and halves _anglescale into 0 to 1 as
    // std::to_string writes it.
    #[test]
    fn arghrad_keys_are_renamed_in_order() {
        let mut light = dict(&[
            ("_falloff", "1"),
            ("delay", "2"),
            ("_distance", "300"),
            ("_fade", "0.5"),
            ("_angfade", "3"),
            ("classname", "light"),
        ]);
        light.arghrad_keys();
        let pairs: Vec<(&str, &str)> = light
            .pairs()
            .iter()
            .map(|(k, v)| {
                (
                    core::str::from_utf8(k).unwrap(),
                    core::str::from_utf8(v).unwrap(),
                )
            })
            .collect();
        assert_eq!(
            pairs,
            [
                ("delay", "2"),
                ("classname", "light"),
                ("delay", "1"),
                ("_falloff", "300"),
                ("wait", "0.5"),
                ("_anglescale", "1.000000"),
            ]
        );
        assert_eq!(
            light.get(b"delay"),
            b"2",
            "the first pair of a key is the one read"
        );
        let mut half = dict(&[("_angwait", "0.25")]);
        half.arghrad_keys();
        assert_eq!(half.get(b"_anglescale"), b"0.125000");
        let mut plain = dict(&[("light", "200")]);
        plain.arghrad_keys();
        assert_eq!(plain.pairs(), dict(&[("light", "200")]).pairs());
    }

    // spec LIGHT-9.14: _minlight_mottle is a number, on when not 0; _sky_surface a colour;
    // _choplight another name of _surflightsubdivision.
    #[test]
    fn world_keys_have_ericw_tools_kinds() {
        let (world, _) = read_world(&[
            ("_minlight_mottle", "-1"),
            ("_sky_surface", "1 0.5 0"),
            ("_choplight", "32"),
        ]);
        assert!(world.minlight_mottle.is_nonzero());
        assert_eq!(world.sky_surface.get(), Vec3::new(255.0, 127.5, 0.0));
        assert_eq!(world.surflightsubdivision.get(), 32.0);
        assert!(
            !read_world(&[("_minlight_mottle", "0")])
                .0
                .minlight_mottle
                .is_nonzero()
        );
    }

    // spec LIGHT-9.6: a colour whose three numbers are each 0 to 1 is scaled by 255.
    #[test]
    fn a_colour_of_fractions_is_scaled_to_bytes() {
        assert_eq!(
            colour_of(Vec3::new(1.0, 0.5, 0.0)),
            Vec3::new(255.0, 127.5, 0.0)
        );
        assert_eq!(
            colour_of(Vec3::new(255.0, 0.5, 0.0)),
            Vec3::new(255.0, 0.5, 0.0)
        );
        assert_eq!(
            colour_of(Vec3::new(-0.1, 0.5, 0.0)),
            Vec3::new(-0.1, 0.5, 0.0)
        );
    }

    // spec LIGHT-10.1: light is a brightness, or a colour and a brightness, or a colour alone.
    // spec LIGHT-9.3: _color, a key of the map, outweighs the colour a light value implies,
    // whichever comes first.
    #[test]
    fn a_light_value_may_carry_its_colour() {
        let plain = LightKeys::read(&dict(&[("light", "150")]), &mut Vec::new());
        assert_eq!(plain.light.get(), 150.0);
        assert!(plain.light.is_changed());
        let four = LightKeys::read(&dict(&[("_light", "255 128 0 400")]), &mut Vec::new());
        assert_eq!(four.light.get(), 400.0);
        assert_eq!(four.color.get(), Vec3::new(255.0, 128.0, 0.0));
        let three = LightKeys::read(&dict(&[("light", "1 0 0")]), &mut Vec::new());
        assert_eq!(three.light.get(), 300.0);
        assert!(!three.light.is_changed());
        assert_eq!(three.color.get(), Vec3::new(255.0, 0.0, 0.0));
        let both = LightKeys::read(
            &dict(&[("_color", "0 0 1"), ("light", "1 0 0 200")]),
            &mut Vec::new(),
        );
        assert_eq!(both.color.get(), Vec3::new(0.0, 0.0, 255.0));
        let unread = LightKeys::read(&dict(&[("light", "1 x")]), &mut Vec::new());
        assert!(!unread.light.is_changed());
        assert!(
            !LightKeys::read(&dict(&[("light", "1 2")]), &mut Vec::new())
                .light
                .is_changed()
        );
    }

    // spec LIGHT-10.3: delay names a formula by number or by name; a number that names none
    // is unknown.
    #[test]
    fn delay_is_a_formula_by_number_or_name() {
        let of = |text: &str| {
            LightKeys::read(&dict(&[("delay", text)]), &mut Vec::new())
                .formula
                .get()
        };
        assert_eq!(of("0"), Formula::Linear);
        assert_eq!(of("1"), Formula::Inverse);
        assert_eq!(of("2"), Formula::Inverse2);
        assert_eq!(of("3"), Formula::Infinite);
        assert_eq!(of("4"), Formula::LocalMin);
        assert_eq!(of("5"), Formula::Inverse2A);
        assert_eq!(of("inverse2a"), Formula::Inverse2A);
        assert_eq!(of("9"), Formula::Unknown);
        assert_eq!(of("fast"), Formula::Linear, "a word that is no formula");
        let mut notes = Vec::new();
        assert_eq!(
            LightKeys::read(&dict(&[("style", "999")]), &mut notes)
                .style
                .get(),
            999
        );
        assert!(notes.is_empty());
        assert_eq!(
            LightKeys::read(&dict(&[("style", "70000")]), &mut notes)
                .style
                .get(),
            65534
        );
        assert_eq!(
            notes,
            [LightWarning::OutOfRange {
                name: "style".to_owned(),
                value: "70000".to_owned(),
                limit: Limit::Maximum,
                bound: "65534".to_owned(),
            }]
        );
        assert_eq!(
            LightKeys::read(&dict(&[("_dirt", "-1")]), &mut Vec::new()).dirt(),
            Dirt::Off
        );
        assert_eq!(
            LightKeys::read(&dict(&[("_dirt", "1")]), &mut Vec::new()).dirt(),
            Dirt::On
        );
        assert_eq!(LightKeys::default().dirt(), Dirt::World);
    }

    // spec LIGHT-13.1: a model's phong angle is _phong_angle, or 89 with _phong.
    #[test]
    fn a_models_phong_angle_is_its_key_or_the_default() {
        let angle = |pairs: &[(&str, &str)]| ModelKeys::read(&dict(pairs)).resolved_phong_angle();
        assert_eq!(angle(&[("_phong", "1")]), 89.0);
        assert_eq!(angle(&[("_phong", "1"), ("_phong_angle", "45")]), 45.0);
        assert_eq!(angle(&[("_phong_angle", "30")]), 30.0);
        assert_eq!(angle(&[("_phong", "0")]), 0.0);
        let keys = ModelKeys::read(&dict(&[("_shadow", "1"), ("alpha", "0.5")]));
        assert!(keys.shadow.is_on());
        assert_eq!(keys.alpha.get(), 0.5);
        assert!(keys.alpha.is_changed());
    }

    // spec LIGHT-8.6: an entity is written with its keys in the order read, a key set again
    // keeping its place.
    #[test]
    fn a_dict_keeps_its_keys_in_order() {
        let mut entity = dict(&[("classname", "light"), ("origin", "1 2 3")]);
        entity.set(b"classname", b"light_torch".to_vec());
        entity.set(b"style", b"32".to_vec());
        let mut out = Vec::new();
        entity.write(&mut out);
        assert_eq!(
            out,
            b"{\n\"classname\" \"light_torch\"\n\"origin\" \"1 2 3\"\n\"style\" \"32\"\n}\n"
        );
        assert_eq!(entity.vector(b"origin"), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(entity.vector(b"style"), Vec3::new(32.0, 0.0, 0.0));
        assert_eq!(entity.int(b"style"), 32);
        assert_eq!(entity.float(b"style"), 32.0);
        assert_eq!(entity.get(b"missing"), b"");
        entity.remove(b"origin");
        assert_eq!(entity.pairs().len(), 2);
    }
}
