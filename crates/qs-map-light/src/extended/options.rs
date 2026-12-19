// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/settings.cc, parse, parseInternal, common_settings
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/settings.hh, parse, set_value
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, light_settings, light_postinitialize, CheckNoDebugModeSet

//! `light`'s own settings and its command line (LIGHT-9.12). ericw-tools keeps the
//! worldspawn's keys and `light`'s options in one container, so each is read from either: the
//! command line's options before the map's name, at the command line's weight, and the
//! worldspawn's keys after, at the map's.

use std::collections::{BTreeMap, BTreeSet};

use super::keys::{Read, Setting, Source, Value, World};
use crate::{AXES, LightWarning, Sampling, Vec3};

/// `LIGHT_EQUAL_EPSILON`, `-gate`'s default.
const GATE: f32 = 0.001;
/// `-sunsamples`' default and bounds.
const SUNSAMPLES: i32 = 64;
const SUNSAMPLES_MIN: i32 = 8;
const SUNSAMPLES_MAX: i32 = 2048;
/// `-soft` with no number: the radius the supersampling implies.
const SOFT_AUTO: i32 = -1;
/// `-surflight_subdivide`'s default and bounds.
const SURFLIGHT_SUBDIVIDE: f32 = 128.0;
const SURFLIGHT_SUBDIVIDE_MAX: f32 = 2048.0;
/// `-world_units_per_luxel`'s top.
const WORLD_UNITS_PER_LUXEL_MAX: f32 = 1024.0;
/// `-facestyles`' default, the styles a face holds without a BSPX lump.
const FACESTYLES: i32 = 4;
/// `-lmshift`'s default.
const LMSHIFT: i32 = 4;
/// `-lightgrid_dist`'s default on each axis.
const LIGHTGRID_DIST: f32 = 32.0;
/// `INVALID_LIGHTSTYLE`: `compilerstyle_max` when `-facestyles` is given.
const INVALID_LIGHTSTYLE: &[u8] = b"65535";
/// `-tex_saturation_boost`'s top.
const SATURATION_MAX: f32 = 1.0;
/// The prefix of an invertible flag's other name.
const NO: &str = "no";

/// `-emissivequality`: how many points a surface light is made of (LIGHT-9.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmissiveQuality {
    /// `LOW`, 0: one at the face's middle.
    #[default]
    Low,
    /// `MEDIUM`, 1: the middle and every corner.
    Medium,
    /// `HIGH`, 2, or any other number: points spread over the face.
    High,
}

/// `surflight_gate` but at `HIGH`: what a surface light's or a bounce's point gives a
/// sample at most this on every channel is not traced (LIGHT-20.5).
const EMITTED_GATE: f32 = 0.01;

impl EmissiveQuality {
    /// `surflight_gate`: 0 at `HIGH`, else 0.01 (LIGHT-20.9).
    pub(crate) const fn gate(self) -> f32 {
        match self {
            Self::Low | Self::Medium => EMITTED_GATE,
            Self::High => 0.0,
        }
    }
}

/// `-visapprox`: how a light finds the faces it may reach (LIGHT-9.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VisApprox {
    /// `auto`, 0: by the BSP's visibility when it has some, else by rays.
    #[default]
    Auto,
    /// `none`, 1, or any number past 3: every face.
    None,
    /// `vis`, 2: the BSP's visibility.
    Vis,
    /// `rays`, 3: a box found by rays.
    Rays,
}

/// `-lightgrid_format`: the BSPX lump a light grid is written to (LIGHT-9.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightgridFormat {
    /// `octree`, 0: `LIGHTGRID_OCTREE`.
    #[default]
    Octree,
    /// `lightgrids`, 1: `LIGHTGRIDS`.
    Lightgrids,
    /// Any other number: no lump.
    Unwritten,
}

/// `-filepriority`: whether loose files or archives are searched first (LIGHT-9.12).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilePriority {
    /// `loose`, 0.
    #[default]
    Loose,
    /// `archive`, 1, or any other number.
    Archive,
}

/// What a debug option writes to the lightmaps in place of the light; one at a time
/// (LIGHT-9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugMode {
    /// `-dirtdebug`, `-debugdirt`: the dirt alone.
    Dirt,
    /// `-bouncedebug`: the bounced light alone.
    Bounce,
    /// `-bouncelightsdebug`: the bounce emitters' light alone.
    BounceLights,
    /// `-phongdebug`: the smoothed normals.
    Phong,
    /// `-phongdebug_obj`: the map as an `.obj` with its smoothed normals.
    PhongObj,
    /// `-debugoccluded`: which samples are in solid.
    Occluded,
    /// `-debugneighbours`: the faces beside `-debugface`'s.
    Neighbours,
    /// `-debugmottle`: the mottle pattern.
    Mottle,
}

/// A setting that is on or off (LIGHT-9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Switch {
    /// `-surflight_dump`: the surface lights written as a `.map`.
    SurflightDump,
    /// `-onlyents`: the entities rewritten, the lighting left.
    OnlyEnts,
    /// `-wrnormals`: the faces' normals written to a BSPX lump.
    WriteNormals,
    /// `-novanilla`: no lighting in the BSP's own lump.
    NoVanilla,
    /// `-arghradcompat`: Arghrad's light keys read.
    ArghradCompat,
    /// `-nolighting`: only switchable lights lit.
    NoLighting,
    /// `-highlightseams`: hidden samples drawn red.
    HighlightSeams,
    /// `-litonly`: only the `.lit` written.
    LitOnly,
    /// `-nolights`: light entities ignored.
    NoLights,
    /// `-exportobj`: the map written as an `.obj`.
    ExportObj,
    /// `-lightgrid`: a light grid written.
    Lightgrid,
    /// `-debug_lightgrid_octree`: the light grid's octree written as a `.octree.prt`.
    DebugLightgridOctree,
    /// `-lowpriority`, on by default: run below other processes.
    LowPriority,
    /// `-log`, `-nolog`, on by default: a log file written.
    Log,
    /// `-verbose`, `-v`.
    Verbose,
    /// `-nopercent`.
    NoPercent,
    /// `-nostat`.
    NoStat,
    /// `-noprogress`.
    NoProgress,
    /// `-nocolor`.
    NoColor,
    /// `-q2rtx`: `-nolighting` and `-wrnormals` unless given.
    Q2rtx,
    /// `-defaultpaths`, `-nodefaultpaths`, on by default.
    DefaultPaths,
    /// `-logappend`.
    LogAppend,
}

impl Switch {
    /// Every switch.
    const ALL: [Self; 22] = [
        Self::SurflightDump,
        Self::OnlyEnts,
        Self::WriteNormals,
        Self::NoVanilla,
        Self::ArghradCompat,
        Self::NoLighting,
        Self::HighlightSeams,
        Self::LitOnly,
        Self::NoLights,
        Self::ExportObj,
        Self::Lightgrid,
        Self::DebugLightgridOctree,
        Self::LowPriority,
        Self::Log,
        Self::Verbose,
        Self::NoPercent,
        Self::NoStat,
        Self::NoProgress,
        Self::NoColor,
        Self::Q2rtx,
        Self::DefaultPaths,
        Self::LogAppend,
    ];

    /// Its names.
    const fn names(self) -> &'static [&'static str] {
        match self {
            Self::SurflightDump => &["surflight_dump"],
            Self::OnlyEnts => &["onlyents"],
            Self::WriteNormals => &["wrnormals"],
            Self::NoVanilla => &["novanilla"],
            Self::ArghradCompat => &["arghradcompat"],
            Self::NoLighting => &["nolighting"],
            Self::HighlightSeams => &["highlightseams"],
            Self::LitOnly => &["litonly"],
            Self::NoLights => &["nolights"],
            Self::ExportObj => &["exportobj"],
            Self::Lightgrid => &["lightgrid"],
            Self::DebugLightgridOctree => &["debug_lightgrid_octree"],
            Self::LowPriority => &["lowpriority"],
            Self::Log => &["log"],
            Self::Verbose => &["verbose", "v"],
            Self::NoPercent => &["nopercent"],
            Self::NoStat => &["nostat"],
            Self::NoProgress => &["noprogress"],
            Self::NoColor => &["nocolor"],
            Self::Q2rtx => &["q2rtx"],
            Self::DefaultPaths => &["defaultpaths"],
            Self::LogAppend => &["logappend"],
        }
    }

    /// Its default.
    const fn default_on(self) -> bool {
        matches!(self, Self::LowPriority | Self::Log | Self::DefaultPaths)
    }

    /// Whether `no<name>` turns it off: `setting_invertible_bool`.
    const fn invertible(self) -> bool {
        matches!(self, Self::Log | Self::DefaultPaths)
    }

    /// The switch `name` names and how it reads it, `no<name>` of an invertible switch
    /// inverted.
    fn named(name: &str) -> Option<(Self, Sense)> {
        Self::ALL.into_iter().find_map(|switch| {
            if switch.names().contains(&name) {
                return Some((switch, Sense::AsGiven));
            }
            let inverted = name.strip_prefix(NO)?;
            (switch.invertible() && switch.names().contains(&inverted))
                .then_some((switch, Sense::Inverted))
        })
    }
}

/// How a switch's name reads its value: `setting_invertible_bool`'s `no<name>` inverts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sense {
    /// The switch's own name: its value as given.
    AsGiven,
    /// `no<name>`: its value inverted.
    Inverted,
}

/// A file or lump the coloured light is written to (LIGHT-9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LitOutput {
    /// `-lit`: a `.lit` file.
    Lit,
    /// `-lit2`: a `.lit2` file.
    Lit2,
    /// `-bspxlit`: an `RGBLIGHTING` lump.
    Bspx,
    /// `-hdr`: a `.lit` of E5BGR9 samples.
    LitHdr,
    /// `-bspxhdr`: a `LIGHTING_E5BGR9` lump.
    BspxHdr,
}

/// A file or lump the light's directions are written to (LIGHT-9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LuxOutput {
    /// `-lux`: a `.lux` file.
    Lux,
    /// `-bspxlux`: a `LIGHTINGDIR` lump.
    Bspx,
}

/// Why a command line does not read, or a debug mode is given twice (LIGHT-9.12):
/// ericw-tools' `parse_exception`s and `Error`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionError {
    /// `stray "-" in command line; please check your parameters`.
    Stray,
    /// `-help`, `-h` or `-?`: the usage is printed and `light` stops.
    Help,
    /// `-rst`: the documentation is printed.
    Documentation,
    /// `unknown option "<name>"`.
    Unknown(String),
    /// `invalid value for option "<name>"; should be in format <format>`.
    InvalidValue {
        /// The option as given, its hyphens taken off.
        name: String,
        /// The format its value takes.
        format: &'static str,
    },
    /// `Only one debug mode is allowed at a time`.
    TwoDebugModes,
    /// `-debugneighbours without -debugface specified`.
    NeighboursWithoutFace,
}

impl core::fmt::Display for OptionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Stray => f.write_str("stray \"-\" in command line; please check your parameters"),
            Self::Help => f.write_str("usage: light [-help/-h/-?] [-options] mapname.bsp"),
            Self::Documentation => f.write_str("light's settings documentation"),
            Self::Unknown(name) => write!(f, "unknown option \"{name}\""),
            Self::InvalidValue { name, format } => {
                write!(
                    f,
                    "invalid value for option \"{name}\"; should be in format {format}"
                )
            }
            Self::TwoDebugModes => f.write_str("Only one debug mode is allowed at a time"),
            Self::NeighboursWithoutFace => {
                f.write_str("-debugneighbours without -debugface specified")
            }
        }
    }
}

impl core::error::Error for OptionError {}

/// How a setting reads the tokens after its name on the command line: which it looks at, and
/// which it takes (LIGHT-9.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arity {
    /// `setting_func`, `setting_extra`: none.
    Nothing,
    /// `setting_bool`: the next, taken when it is `1`, `0` or `-1`.
    Flag,
    /// `setting_numeric<float>`: the next, taken when `std::stod` reads it.
    Scalar,
    /// `setting_numeric<int32_t>`, `setting_soft`: the next, taken when `std::stoull` reads it.
    Whole,
    /// `setting_enum`: the next, taken when it is one of the labels or `std::stoi` reads it.
    Choice(&'static [&'static str]),
    /// `setting_vec3`, `setting_color`: the next three, taken whatever they are.
    Vector,
    /// `setting_mangle`: up to three, each taken while `std::stod` reads it.
    Mangle,
    /// `setting_string`, `setting_path`, `setting_set`: the next, whatever it is.
    Word,
}

impl Arity {
    /// The format a setting of this arity names in `invalid value`.
    const fn format(self) -> &'static str {
        match self {
            Self::Nothing | Self::Flag => "",
            Self::Scalar | Self::Whole => "n",
            Self::Choice(_) => "choice",
            Self::Vector | Self::Mangle => "x y z",
            Self::Word => "\"str\"",
        }
    }

    /// The tokens a setting of this arity looks at, joined by spaces, and how many of them
    /// it takes off `tokens`.
    fn take(self, tokens: &mut Tokens<'_>) -> Vec<u8> {
        let peeked = tokens.peek();
        let (looked, taken): (Vec<&str>, usize) = match self {
            Self::Nothing => (Vec::new(), 0),
            Self::Flag => (
                peeked.into_iter().collect(),
                usize::from(matches!(peeked, Some("1" | "0" | "-1"))),
            ),
            Self::Scalar => (
                peeked.into_iter().collect(),
                usize::from(peeked.is_some_and(|token| Value::number(token.as_bytes()).is_some())),
            ),
            Self::Whole => (
                peeked.into_iter().collect(),
                usize::from(peeked.is_some_and(|token| Value(token.as_bytes()).int().is_some())),
            ),
            Self::Choice(labels) => (
                peeked.into_iter().collect(),
                usize::from(peeked.is_some_and(|token| {
                    labels.contains(&token) || Value(token.as_bytes()).int().is_some()
                })),
            ),
            Self::Vector => {
                let looked: Vec<&str> = tokens.rest.iter().take(AXES).map(String::as_str).collect();
                let taken = looked.len();
                (looked, taken)
            }
            Self::Mangle => {
                let looked: Vec<&str> = tokens
                    .rest
                    .iter()
                    .take(AXES)
                    .map(String::as_str)
                    .take_while(|token| Value::number(token.as_bytes()).is_some())
                    .collect();
                let taken = looked.len();
                (looked, taken)
            }
            Self::Word => (peeked.into_iter().collect(), usize::from(peeked.is_some())),
        };
        tokens.skip(taken);
        looked.join(" ").into_bytes()
    }
}

/// The tokens of a command line, read one at a time with a look at the next.
struct Tokens<'a> {
    rest: &'a [String],
}

impl<'a> Tokens<'a> {
    /// `parse_token (PARSE_PEEK)`.
    fn peek(&self) -> Option<&'a str> {
        self.rest.first().map(String::as_str)
    }

    /// `count` calls of `parse_token ()`.
    fn skip(&mut self, count: usize) {
        self.rest = self.rest.get(count..).unwrap_or_default();
    }
}

/// `light`'s own settings and `common_settings`', with what its function options gave
/// (`light_settings` less `worldspawn_keys`; LIGHT-9.12).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LightSettings {
    switches: BTreeMap<Switch, Setting<bool>>,
    pub(crate) surflight_subdivide: Setting<f32>,
    pub(crate) gate: Setting<f32>,
    pub(crate) sunsamples: Setting<i32>,
    pub(crate) debugface: Setting<Vec3>,
    pub(crate) debugvert: Setting<Vec3>,
    pub(crate) soft: Setting<i32>,
    pub(crate) radlights: Setting<BTreeSet<Vec<u8>>>,
    pub(crate) lightmap_scale: Setting<i32>,
    pub(crate) extra: Setting<Sampling>,
    pub(crate) emissivequality: Setting<EmissiveQuality>,
    pub(crate) visapprox: Setting<VisApprox>,
    pub(crate) world_units_per_luxel: Setting<f32>,
    pub(crate) facestyles: Setting<i32>,
    pub(crate) lmshift: Setting<i32>,
    pub(crate) lightgrid_dist: Setting<Vec3>,
    pub(crate) lightgrid_format: Setting<LightgridFormat>,
    pub(crate) threads: Setting<i32>,
    pub(crate) gamedir: Setting<Vec<u8>>,
    pub(crate) basedir: Setting<Vec<u8>>,
    pub(crate) filepriority: Setting<FilePriority>,
    pub(crate) paths: Setting<BTreeSet<Vec<u8>>>,
    pub(crate) tex_saturation_boost: Setting<f32>,
    pub(crate) logfile: Setting<Vec<u8>>,
    /// `write_litfile`.
    pub(crate) lit: BTreeSet<LitOutput>,
    /// `write_luxfile`.
    pub(crate) lux: BTreeSet<LuxOutput>,
    /// `debugmode`.
    pub(crate) debug: Option<DebugMode>,
}

/// `logfile`'s default: the tool names it.
const LOGFILE: &[u8] = b"auto";

impl Default for LightSettings {
    fn default() -> Self {
        Self {
            switches: Switch::ALL
                .into_iter()
                .map(|switch| (switch, Setting::new(switch.default_on())))
                .collect(),
            surflight_subdivide: Setting::new(SURFLIGHT_SUBDIVIDE),
            gate: Setting::new(GATE),
            sunsamples: Setting::new(SUNSAMPLES),
            debugface: Setting::new(Vec3::splat(f32::NAN)),
            debugvert: Setting::new(Vec3::splat(f32::NAN)),
            soft: Setting::new(0),
            radlights: Setting::new(BTreeSet::new()),
            lightmap_scale: Setting::new(0),
            extra: Setting::new(Sampling::Fast),
            emissivequality: Setting::new(EmissiveQuality::Low),
            visapprox: Setting::new(VisApprox::Auto),
            world_units_per_luxel: Setting::new(0.0),
            facestyles: Setting::new(FACESTYLES),
            lmshift: Setting::new(LMSHIFT),
            lightgrid_dist: Setting::new(Vec3::splat(LIGHTGRID_DIST)),
            lightgrid_format: Setting::new(LightgridFormat::Octree),
            threads: Setting::new(0),
            gamedir: Setting::new(Vec::new()),
            basedir: Setting::new(Vec::new()),
            filepriority: Setting::new(FilePriority::Loose),
            paths: Setting::new(BTreeSet::new()),
            tex_saturation_boost: Setting::new(0.0),
            logfile: Setting::new(LOGFILE.to_vec()),
            lit: BTreeSet::new(),
            lux: BTreeSet::new(),
            debug: None,
        }
    }
}

/// `-emissivequality`'s labels.
const EMISSIVE_LABELS: &[&str] = &["LOW", "MEDIUM", "HIGH"];
/// `-visapprox`'s labels.
const VISAPPROX_LABELS: &[&str] = &["auto", "none", "vis", "rays"];
/// `-lightgrid_format`'s labels.
const LIGHTGRID_LABELS: &[&str] = &["octree", "lightgrids"];
/// `-filepriority`'s labels.
const FILEPRIORITY_LABELS: &[&str] = &["loose", "archive"];

impl LightSettings {
    /// How many tokens the setting `name` takes on the command line, none when `name` names
    /// no setting of `light`'s own.
    fn arity(name: &str) -> Option<Arity> {
        if Switch::named(name).is_some() || matches!(name, "quiet" | "noverbose") {
            return Some(Arity::Flag);
        }
        Some(match name {
            "surflight_subdivide" | "gate" | "world_units_per_luxel" | "tex_saturation_boost" => {
                Arity::Scalar
            }
            "sunsamples" | "soft" | "lightmap_scale" | "facestyles" | "lmshift" | "threads" => {
                Arity::Whole
            }
            "debugface" | "debugvert" | "lightgrid_dist" => Arity::Vector,
            "radlights" | "gamedir" | "basedir" | "path" | "logfile" => Arity::Word,
            "emissivequality" => Arity::Choice(EMISSIVE_LABELS),
            "visapprox" => Arity::Choice(VISAPPROX_LABELS),
            "lightgrid_format" => Arity::Choice(LIGHTGRID_LABELS),
            "filepriority" => Arity::Choice(FILEPRIORITY_LABELS),
            "extra" | "extra4" | "lit" | "lit2" | "bspxlit" | "lux" | "bspxlux" | "bspxonly"
            | "bspx" | "hdr" | "bspxhdr" | "dirtdebug" | "debugdirt" | "bouncedebug"
            | "bouncelightsdebug" | "phongdebug" | "phongdebug_obj" | "debugoccluded"
            | "debugneighbours" | "debugmottle" => Arity::Nothing,
            _ => return None,
        })
    }

    /// Whether `switch` is on.
    pub(crate) fn has(&self, switch: Switch) -> bool {
        self.switches.get(&switch).is_some_and(Setting::get)
    }

    /// Whether `switch` was given.
    fn given(&self, switch: Switch) -> bool {
        self.switches.get(&switch).is_some_and(Setting::is_changed)
    }

    /// The setting of `switch`.
    fn switch_mut(&mut self, switch: Switch) -> Option<&mut Setting<bool>> {
        self.switches.get_mut(&switch)
    }

    /// `CheckNoDebugModeSet`, then the mode.
    fn debug_mode(&mut self, mode: DebugMode) -> Result<Read, OptionError> {
        if self.debug.is_some() {
            return Err(OptionError::TwoDebugModes);
        }
        self.debug = Some(mode);
        Ok(Read::Set)
    }

    /// `setting_set::parse`: `value`'s first token added to `set`'s values.
    fn add_to(set: &mut Setting<BTreeSet<Vec<u8>>>, value: Value<'_>, source: Source) -> Read {
        let Some(word) = value.word() else {
            return Read::Invalid;
        };
        if source >= set.source() {
            let mut values = set.get();
            values.insert(word);
            set.set(values, source);
        }
        Read::Set
    }

    /// `setting_enum::parse`: the place among `labels` of `value`'s first token, else the
    /// number `std::stoi` reads from it.
    fn choice(value: Value<'_>, labels: &[&str]) -> Option<i32> {
        let token = value.tokens().next()?;
        match labels.iter().position(|label| label.as_bytes() == token) {
            Some(at) => i32::try_from(at).ok(),
            None => Value(token).int(),
        }
    }

    /// One of `light`'s own settings read from `value` at `source`'s weight, bounded
    /// settings clamped with a warning in `notes`.
    ///
    /// # Errors
    ///
    /// [`OptionError::TwoDebugModes`] for a second debug mode.
    pub(crate) fn set(
        &mut self,
        name: &str,
        value: Value<'_>,
        source: Source,
        notes: &mut Vec<LightWarning>,
    ) -> Result<Read, OptionError> {
        if let Some((switch, sense)) = Switch::named(name) {
            if let Some(setting) = self.switch_mut(switch) {
                let flag = value.flag();
                setting.set(
                    match sense {
                        Sense::AsGiven => flag,
                        Sense::Inverted => !flag,
                    },
                    source,
                );
            }
            return Ok(Read::Set);
        }
        Ok(match name {
            // `setting_redirect`: each of the three reads the value.
            "quiet" | "noverbose" => {
                for switch in [Switch::NoPercent, Switch::NoStat, Switch::NoProgress] {
                    if let Some(setting) = self.switch_mut(switch) {
                        setting.set(value.flag(), source);
                    }
                }
                Read::Set
            }
            "surflight_subdivide" => self.surflight_subdivide.read_bounded(
                source,
                value.scalar(),
                ("surflight_subdivide", 1.0, SURFLIGHT_SUBDIVIDE_MAX),
                notes,
            ),
            "gate" => self.gate.read_as(source, value.scalar()),
            "sunsamples" => self.sunsamples.read_bounded(
                source,
                value.int(),
                ("sunsamples", SUNSAMPLES_MIN, SUNSAMPLES_MAX),
                notes,
            ),
            "debugface" => self.debugface.read_as(source, value.vec3()),
            "debugvert" => self.debugvert.read_as(source, value.vec3()),
            // `setting_soft::parse`: no token is no value; a token that is no number is -1.
            "soft" => match value.tokens().next() {
                None => Read::Invalid,
                Some(_) => self.soft.read_bounded(
                    source,
                    Some(value.int().unwrap_or(SOFT_AUTO)),
                    ("soft", SOFT_AUTO, i32::MAX),
                    notes,
                ),
            },
            "radlights" => Self::add_to(&mut self.radlights, value, source),
            "lightmap_scale" => self.lightmap_scale.read_as(source, value.int()),
            // `setting_extra::parse`: the name says which; no value is read.
            "extra" => {
                self.extra.set(Sampling::Extra, source);
                Read::Set
            }
            "extra4" => {
                self.extra.set(Sampling::Extra4, source);
                Read::Set
            }
            "emissivequality" => self.emissivequality.read_as(
                source,
                Self::choice(value, EMISSIVE_LABELS).map(|at| match at {
                    0 => EmissiveQuality::Low,
                    1 => EmissiveQuality::Medium,
                    _ => EmissiveQuality::High,
                }),
            ),
            "visapprox" => self.visapprox.read_as(
                source,
                Self::choice(value, VISAPPROX_LABELS).map(|at| match at {
                    0 => VisApprox::Auto,
                    2 => VisApprox::Vis,
                    3 => VisApprox::Rays,
                    _ => VisApprox::None,
                }),
            ),
            "world_units_per_luxel" => self.world_units_per_luxel.read_bounded(
                source,
                value.scalar(),
                ("world_units_per_luxel", 0.0, WORLD_UNITS_PER_LUXEL_MAX),
                notes,
            ),
            "facestyles" => self.facestyles.read_as(source, value.int()),
            "lmshift" => self.lmshift.read_as(source, value.int()),
            "lightgrid_dist" => self.lightgrid_dist.read_as(source, value.vec3()),
            "lightgrid_format" => self.lightgrid_format.read_as(
                source,
                Self::choice(value, LIGHTGRID_LABELS).map(|at| match at {
                    0 => LightgridFormat::Octree,
                    1 => LightgridFormat::Lightgrids,
                    _ => LightgridFormat::Unwritten,
                }),
            ),
            "threads" => self.threads.read_as(source, value.int()),
            "gamedir" => self.gamedir.read_as(source, value.word()),
            "basedir" => self.basedir.read_as(source, value.word()),
            "filepriority" => self.filepriority.read_as(
                source,
                Self::choice(value, FILEPRIORITY_LABELS).map(|at| match at {
                    0 => FilePriority::Loose,
                    _ => FilePriority::Archive,
                }),
            ),
            "path" => Self::add_to(&mut self.paths, value, source),
            "tex_saturation_boost" => self.tex_saturation_boost.read_bounded(
                source,
                value.scalar(),
                ("tex_saturation_boost", 0.0, SATURATION_MAX),
                notes,
            ),
            "logfile" => self.logfile.read_as(source, value.word()),
            "lit" => self.write_lit(LitOutput::Lit),
            "lit2" => self.write_lit(LitOutput::Lit2),
            "bspxlit" => self.write_lit(LitOutput::Bspx),
            "hdr" => self.write_lit(LitOutput::LitHdr),
            "bspxhdr" => self.write_lit(LitOutput::BspxHdr),
            "lux" => self.write_lux(LuxOutput::Lux),
            "bspxlux" => self.write_lux(LuxOutput::Bspx),
            "bspx" => {
                self.write_lit(LitOutput::Bspx);
                self.write_lux(LuxOutput::Bspx)
            }
            "bspxonly" => {
                self.write_lit(LitOutput::Bspx);
                if let Some(setting) = self.switch_mut(Switch::NoVanilla) {
                    setting.set(true, source);
                }
                self.write_lux(LuxOutput::Bspx)
            }
            "dirtdebug" | "debugdirt" => self.debug_mode(DebugMode::Dirt)?,
            "bouncedebug" => self.debug_mode(DebugMode::Bounce)?,
            "bouncelightsdebug" => self.debug_mode(DebugMode::BounceLights)?,
            "phongdebug" => self.debug_mode(DebugMode::Phong)?,
            "phongdebug_obj" => self.debug_mode(DebugMode::PhongObj)?,
            "debugoccluded" => self.debug_mode(DebugMode::Occluded)?,
            "debugneighbours" => self.debug_mode(DebugMode::Neighbours)?,
            "debugmottle" => self.debug_mode(DebugMode::Mottle)?,
            _ => Read::Missing,
        })
    }

    /// `write_litfile |= output`.
    fn write_lit(&mut self, output: LitOutput) -> Read {
        self.lit.insert(output);
        Read::Set
    }

    /// `write_luxfile |= output`.
    fn write_lux(&mut self, output: LuxOutput) -> Read {
        self.lux.insert(output);
        Read::Set
    }

    /// The radius `-soft` blurs by, 0 for none.
    pub(crate) fn soft_radius(&self) -> usize {
        usize::try_from(self.soft.get()).unwrap_or(0)
    }

    /// The samples a luxel takes: `-extra`'s when given, else `sampling`.
    pub(crate) fn sampling(&self, sampling: Sampling) -> Sampling {
        if self.extra.is_changed() {
            self.extra.get()
        } else {
            sampling
        }
    }

    /// `light_postinitialize`: what the command line's settings imply before the map's keys
    /// are read: `-soft` with no number from the supersampling, `-litonly`'s `.lit` and
    /// `-q2rtx`'s settings; a warning for a `-gate` over 1.
    fn post_initialize(&mut self, notes: &mut Vec<LightWarning>) {
        if self.gate.get() > 1.0 {
            notes.push(LightWarning::GateAboveOne);
        }
        if self.soft.get() == SOFT_AUTO {
            let soft = match self.extra.get() {
                Sampling::Fast => 0,
                Sampling::Extra => 1,
                Sampling::Extra4 => 2,
            };
            self.soft.set(soft, Source::CommandLine);
        }
        if self.has(Switch::LitOnly) {
            self.lit.insert(LitOutput::Lit);
        }
        if self.has(Switch::Q2rtx) {
            if !self.given(Switch::NoLighting)
                && let Some(setting) = self.switch_mut(Switch::NoLighting)
            {
                setting.set(true, Source::Implied);
            }
            if !self.given(Switch::WriteNormals)
                && let Some(setting) = self.switch_mut(Switch::WriteNormals)
            {
                setting.set(true, Source::Implied);
            }
        }
    }
}

impl World {
    /// `light_postinitialize`'s implications (LIGHT-9.12): `light`'s own, then the debug
    /// modes' settings and `-facestyles`' sixteen-bit styles.
    ///
    /// # Errors
    ///
    /// [`OptionError::NeighboursWithoutFace`] for `-debugneighbours` with no `-debugface`.
    pub(crate) fn post_initialize(
        &mut self,
        notes: &mut Vec<LightWarning>,
    ) -> Result<(), OptionError> {
        self.light.post_initialize(notes);
        match self.light.debug {
            Some(DebugMode::Dirt) => self.dirt.set(true, Source::CommandLine),
            Some(DebugMode::Bounce | DebugMode::BounceLights) => {
                self.bounce.set(1, Source::CommandLine);
            }
            Some(DebugMode::Neighbours) if !self.light.debugface.is_changed() => {
                return Err(OptionError::NeighboursWithoutFace);
            }
            _ => {}
        }
        if self.light.facestyles.is_changed() && !self.style_max.is_changed() {
            self.set(
                b"compilerstyle_max",
                Value(INVALID_LIGHTSTYLE),
                Source::CommandLine,
                notes,
            )?;
        }
        Ok(())
    }
}

/// `light`'s command line, read: the settings it gives, by name and value in order, read
/// again into each lighting's settings before the map's keys (LIGHT-9.12). The default is no
/// option.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LightOptions {
    given: Vec<(Vec<u8>, Vec<u8>)>,
}

impl LightOptions {
    /// `setting_container::parse` over `light_settings`: each option a token starting with
    /// `-`, any number of them, then the tokens its value takes; the options end at the first
    /// token not starting with `-`, which with the rest is returned, the map's name.
    ///
    /// # Errors
    ///
    /// [`OptionError`] for a command line `light` stops on.
    ///
    /// Implements LIGHT-9.12.
    pub fn parse(args: &[String]) -> Result<(Self, Vec<String>), OptionError> {
        let mut given = Vec::new();
        let mut world = World::default();
        let mut notes = Vec::new();
        let mut tokens = Tokens { rest: args };
        while let Some(token) = tokens.peek() {
            if !token.starts_with('-') {
                break;
            }
            tokens.skip(1);
            let name = token.trim_start_matches('-');
            match name {
                "" => return Err(OptionError::Stray),
                "help" | "h" | "?" => return Err(OptionError::Help),
                "rst" => return Err(OptionError::Documentation),
                _ => {}
            }
            // `find_setting` takes leading underscores off.
            let found = name.trim_start_matches('_');
            let arity = World::arity(found.as_bytes())
                .or_else(|| LightSettings::arity(found))
                .ok_or_else(|| OptionError::Unknown(name.to_owned()))?;
            let value = arity.take(&mut tokens);
            match world.set(
                found.as_bytes(),
                Value(&value),
                Source::CommandLine,
                &mut notes,
            )? {
                Read::Set => given.push((found.as_bytes().to_vec(), value)),
                Read::Invalid => {
                    return Err(OptionError::InvalidValue {
                        name: name.to_owned(),
                        format: arity.format(),
                    });
                }
                Read::Missing => return Err(OptionError::Unknown(name.to_owned())),
            }
        }
        world.post_initialize(&mut notes)?;
        Ok((Self { given }, tokens.rest.to_vec()))
    }

    /// The settings given, by name and value, in order.
    pub(crate) fn given(&self) -> &[(Vec<u8>, Vec<u8>)] {
        &self.given
    }
}

#[cfg(test)]
mod tests;
