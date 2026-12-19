// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::*;
use crate::Limit;
use crate::Vec3;
use crate::extended::keys::Dict;

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// The command line `line` read, and the map's name it leaves.
fn parse(line: &str) -> (LightOptions, Vec<String>) {
    LightOptions::parse(&args(line)).unwrap()
}

/// The world's settings from the command line `line` and a worldspawn of `pairs`.
fn world_of(line: &str, pairs: &[(&str, &str)]) -> (World, Vec<LightWarning>) {
    let mut dict = Dict::default();
    for (key, value) in pairs {
        dict.set(key.as_bytes(), value.as_bytes().to_vec());
    }
    World::read(&dict, &parse(line).0).unwrap()
}

fn error_of(line: &str) -> OptionError {
    LightOptions::parse(&args(line)).unwrap_err()
}

// spec LIGHT-9.12: the options end at the first token without a hyphen, which with the rest
// is the map's name; any number of hyphens, and leading underscores, are taken off a name.
#[test]
fn options_end_at_the_map_name() {
    let (options, rest) = parse("--extra ---_gate 0.5 start.bsp -soft");
    assert_eq!(rest, ["start.bsp", "-soft"]);
    assert_eq!(
        options.given(),
        [
            (b"extra".to_vec(), Vec::new()),
            (b"gate".to_vec(), b"0.5".to_vec()),
        ]
    );
    let (none, rest) = parse("start.bsp");
    assert_eq!(none, LightOptions::default());
    assert_eq!(rest, ["start.bsp"]);
    assert_eq!(parse("").1, Vec::<String>::new());
}

// spec LIGHT-9.12: a lone hyphen, an unknown name and the help names stop light, as
// ericw-tools' parse_exception does; the unknown name is reported as given.
#[test]
fn bad_options_stop_light() {
    assert_eq!(error_of("- start.bsp"), OptionError::Stray);
    assert_eq!(error_of("--- start.bsp"), OptionError::Stray);
    assert_eq!(
        error_of("-_nonsense start.bsp"),
        OptionError::Unknown("_nonsense".to_owned())
    );
    for help in ["-help", "-h", "-?"] {
        assert_eq!(error_of(help), OptionError::Help);
    }
    assert_eq!(error_of("-rst"), OptionError::Documentation);
    assert_eq!(
        OptionError::Unknown("x".to_owned()).to_string(),
        "unknown option \"x\""
    );
    assert_eq!(
        OptionError::Stray.to_string(),
        "stray \"-\" in command line; please check your parameters"
    );
}

// spec LIGHT-9.12: a number that does not read is an invalid value, named with its format;
// one that may be left out takes its default instead.
#[test]
fn a_number_that_does_not_read_is_invalid_unless_it_may_be_left_out() {
    let invalid = error_of("-gate start.bsp");
    assert_eq!(
        invalid,
        OptionError::InvalidValue {
            name: "gate".to_owned(),
            format: "n",
        }
    );
    assert_eq!(
        invalid.to_string(),
        "invalid value for option \"gate\"; should be in format n"
    );
    let (world, _) = world_of("-bounce start.bsp", &[]);
    assert_eq!(world.bounce.get(), 1);
    assert_eq!(parse("-bounce start.bsp").1, ["start.bsp"]);
    let (world, _) = world_of("-bounce 3 start.bsp", &[]);
    assert_eq!(world.bounce.get(), 3);
}

// spec LIGHT-9.12: a flag takes the next token only when it is 1, 0 or -1; an invertible
// flag's no-name turns it off, and -quiet sets three flags.
#[test]
fn flags_take_only_one_zero_or_minus_one() {
    let (world, _) = world_of("-nolights start.bsp", &[]);
    assert!(world.light.has(Switch::NoLights));
    let (world, _) = world_of("-nolights 0 start.bsp", &[]);
    assert!(!world.light.has(Switch::NoLights));
    let (world, _) = world_of("-nolights -1 -dirt 1 start.bsp", &[]);
    assert!(!world.light.has(Switch::NoLights));
    assert!(world.dirt.get());
    assert_eq!(parse("-nolights 2 start.bsp").1, ["2", "start.bsp"]);
    let (world, _) = world_of("start.bsp", &[]);
    assert!(world.light.has(Switch::Log));
    let (world, _) = world_of("-nolog start.bsp", &[]);
    assert!(!world.light.has(Switch::Log));
    let (world, _) = world_of("-nodefaultpaths 0 start.bsp", &[]);
    assert!(world.light.has(Switch::DefaultPaths));
    let (world, _) = world_of("-quiet start.bsp", &[]);
    for switch in [Switch::NoPercent, Switch::NoStat, Switch::NoProgress] {
        assert!(world.light.has(switch));
    }
    let (world, _) = world_of("-v start.bsp", &[]);
    assert!(world.light.has(Switch::Verbose));
    assert_eq!(
        error_of("-noverbosex start.bsp"),
        OptionError::Unknown("noverbosex".to_owned())
    );
}

// spec LIGHT-9.12: a vector takes three tokens whatever they are, a mangle up to three
// numbers, a choice a label or a number.
#[test]
fn vectors_mangles_and_choices_take_their_tokens() {
    let (world, _) = world_of("-sunlight_color 1 0 0 -sun_mangle 90 -45 start.bsp", &[]);
    assert_eq!(world.sunlight_color.get(), Vec3::new(255.0, 0.0, 0.0));
    assert!(world.sunvec.is_changed());
    assert_eq!(
        error_of("-debugface 1 2 start.bsp"),
        OptionError::InvalidValue {
            name: "debugface".to_owned(),
            format: "x y z",
        }
    );
    assert_eq!(
        error_of("-debugface 1 2"),
        error_of("-debugface 1 2 start.bsp")
    );
    let (world, _) = world_of("-emissivequality MEDIUM -visapprox 7 start.bsp", &[]);
    assert_eq!(world.light.emissivequality.get(), EmissiveQuality::Medium);
    assert_eq!(world.light.visapprox.get(), VisApprox::None);
    let (world, _) = world_of("-emissivequality 9 -lightgrid_format 5 start.bsp", &[]);
    assert_eq!(world.light.emissivequality.get(), EmissiveQuality::High);
    assert_eq!(
        world.light.lightgrid_format.get(),
        LightgridFormat::Unwritten
    );
    assert!(matches!(
        error_of("-emissivequality low start.bsp"),
        OptionError::InvalidValue { .. }
    ));
    let (world, _) = world_of("-radlights a.rad -radlights b.rad -path x start.bsp", &[]);
    assert_eq!(world.light.radlights.get().len(), 2);
    assert_eq!(world.light.paths.get().len(), 1);
}

// spec LIGHT-9.12: -soft with no number is the radius the supersampling implies, whatever
// the order the options come in.
#[test]
fn soft_with_no_number_follows_the_supersampling() {
    for (line, radius, sampling) in [
        ("-soft start.bsp", 0, Sampling::Fast),
        ("-soft -extra start.bsp", 1, Sampling::Extra),
        ("-extra4 -soft start.bsp", 2, Sampling::Extra4),
        ("-extra4 -soft 3 start.bsp", 3, Sampling::Extra4),
    ] {
        let (world, _) = world_of(line, &[]);
        assert_eq!(world.light.soft_radius(), radius, "{line}");
        assert_eq!(world.light.sampling(Sampling::Fast), sampling, "{line}");
    }
    assert_eq!(
        world_of("start.bsp", &[]).0.light.sampling(Sampling::Extra),
        Sampling::Extra
    );
    assert!(matches!(
        error_of("-soft"),
        OptionError::InvalidValue { .. }
    ));
}

// spec LIGHT-9.12: only one debug mode at a time, and -debugneighbours needs -debugface;
// the dirt and bounce modes turn dirt and bounce on.
#[test]
fn debug_modes_are_one_at_a_time() {
    assert_eq!(
        error_of("-dirtdebug -phongdebug start.bsp"),
        OptionError::TwoDebugModes
    );
    assert_eq!(
        error_of("-debugneighbours start.bsp"),
        OptionError::NeighboursWithoutFace
    );
    let (world, _) = world_of("-debugneighbours -debugface 1 2 3 start.bsp", &[]);
    assert_eq!(world.light.debug, Some(DebugMode::Neighbours));
    let (world, _) = world_of("-debugdirt start.bsp", &[("_dirt", "0")]);
    assert!(world.dirt.get(), "the command line outweighs the map");
    let (world, _) = world_of("-bouncelightsdebug start.bsp", &[]);
    assert_eq!(world.bounce.get(), 1);
    let mut dict = Dict::default();
    dict.set(b"_bouncedebug", Vec::new());
    assert_eq!(
        World::read(&dict, &parse("-phongdebug start.bsp").0).err(),
        Some(OptionError::TwoDebugModes)
    );
}

// spec LIGHT-9.12: the command line's settings outweigh the worldspawn's keys, and a
// worldspawn key reaches light's own settings.
#[test]
fn the_command_line_outweighs_the_map() {
    let (world, _) = world_of(
        "-sunlight 100 start.bsp",
        &[("_sunlight", "300"), ("_gate", "0.5")],
    );
    assert_eq!(world.sunlight.get(), 100.0);
    assert_eq!(world.light.gate.get(), 0.5);
    let (world, _) = world_of("-gate 0.25 start.bsp", &[("_gate", "0.5")]);
    assert_eq!(world.light.gate.get(), 0.25);
    let (world, warned) = world_of("start.bsp", &[("_nolights", "1"), ("_choplight", "0")]);
    assert!(world.light.has(Switch::NoLights));
    assert_eq!(world.surflightsubdivision.get(), 1.0);
    assert_eq!(
        warned,
        [LightWarning::OutOfRange {
            name: "surflightsubdivision".to_owned(),
            value: "0".to_owned(),
            limit: Limit::Minimum,
            bound: "1".to_owned(),
        }]
    );
}

// spec LIGHT-9.12: -litonly writes a .lit, -bspxonly the BSPX lumps and no vanilla
// lighting, -q2rtx -nolighting and -wrnormals unless given, and -facestyles sixteen-bit
// styles unless compilerstyle_max is given.
#[test]
fn options_imply_others() {
    let (world, _) = world_of("-litonly start.bsp", &[]);
    assert!(world.light.lit.contains(&LitOutput::Lit));
    let (world, _) = world_of("-bspxonly start.bsp", &[]);
    assert!(world.light.lit.contains(&LitOutput::Bspx));
    assert!(world.light.lux.contains(&LuxOutput::Bspx));
    assert!(world.light.has(Switch::NoVanilla));
    let (world, _) = world_of("-q2rtx start.bsp", &[]);
    assert!(world.light.has(Switch::NoLighting));
    assert!(world.light.has(Switch::WriteNormals));
    let (world, _) = world_of("-q2rtx -wrnormals 0 start.bsp", &[]);
    assert!(!world.light.has(Switch::WriteNormals));
    let (world, _) = world_of("-facestyles 8 start.bsp", &[("_compilerstyle_max", "70")]);
    assert_eq!(world.style_max.get(), 65535);
    let (world, _) = world_of("-facestyles 8 -compilerstyle_max 70 start.bsp", &[]);
    assert_eq!(world.style_max.get(), 70);
    let (world, _) = world_of("start.bsp", &[]);
    assert_eq!(world.style_max.get(), 64);
}

// spec LIGHT-9.13: a command line's value past its bounds is held and warned of; a -gate over
// 1 is warned of.
#[test]
fn out_of_range_options_are_held_and_warned_of() {
    let (world, warned) = world_of("-sunsamples 4 -gate 2 start.bsp", &[]);
    assert_eq!(world.light.sunsamples.get(), 8);
    assert_eq!(
        warned,
        [
            LightWarning::OutOfRange {
                name: "sunsamples".to_owned(),
                value: "4".to_owned(),
                limit: Limit::Minimum,
                bound: "8".to_owned(),
            },
            LightWarning::GateAboveOne,
        ]
    );
    assert_eq!(
        LightWarning::GateAboveOne.to_string(),
        "WARNING: -gate value greater than 1 may cause artifacts"
    );
}
