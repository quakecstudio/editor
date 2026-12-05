// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::*;

/// The templates and warnings of `files`, those beside the map and then the named one.
fn read(files: RadFiles<'_>) -> Result<(Vec<Dict>, Vec<LightWarning>), LightError> {
    let mut dicts = Vec::new();
    let mut warnings = Vec::new();
    files.beside(&mut dicts, &mut warnings)?;
    files.named(&mut dicts, &mut warnings)?;
    Ok((dicts, warnings))
}

// spec LIGHT-16.6: a line of a surface lights file is a texture, three numbers for its colour,
// written back as a float is, and its light; a line with no token is passed over, and one
// with no light has none.
#[test]
fn a_line_is_a_texture_colour_and_light() {
    let text = b"glow 1 0.5 0 200\r\n\n// note\n  sky1 255 2.50 1e1\n";
    let (dicts, warnings) = read(RadFiles {
        map: Some(text),
        ..RadFiles::default()
    })
    .unwrap();
    assert!(warnings.is_empty());
    assert_eq!(dicts.len(), 2);
    assert_eq!(dicts[0].get(b"_surface"), b"glow");
    assert_eq!(dicts[0].get(b"_color"), b"1 0.5 0");
    assert_eq!(dicts[0].get(b"light"), b"200");
    assert_eq!(dicts[1].get(b"_surface"), b"sky1");
    assert_eq!(dicts[1].get(b"_color"), b"255 2.5 10");
    assert_eq!(dicts[1].get(b"light"), b"");
}

// spec LIGHT-16.6: a colour that is not three numbers stops light, as std::stod throws.
#[test]
fn a_colour_not_three_numbers_stops_light() {
    for text in [&b"glow 1 1"[..], b"glow 1 x 1 200", b"glow 1 1 1e999 200"] {
        assert_eq!(
            read(RadFiles {
                lights: Some(text),
                ..RadFiles::default()
            }),
            Err(LightError::RadColour {
                of: EntityText::LightsRad
            })
        );
    }
}

// spec LIGHT-16.6: lights.rad is read, then the map's .rad, then the named file: as entities
// when its name ends in .ent, else as lines; a named file not there is warned of.
#[test]
fn the_files_are_read_in_order() {
    let named = RadFile {
        name: "more.ent",
        text: Some(b"{ \"_surface\" \"trim\" \"light\" \"50\" }"),
    };
    let (dicts, _) = read(RadFiles {
        lights: Some(b"wall 1 1 1 10"),
        map: Some(b"glow 1 1 1 20"),
        named: Some(named),
    })
    .unwrap();
    let surfaces: Vec<&[u8]> = dicts.iter().map(|d| d.get(b"_surface")).collect();
    assert_eq!(surfaces, [&b"wall"[..], b"glow", b"trim"]);
    assert_eq!(dicts[2].get(b"light"), b"50");
    let lines = RadFile {
        name: "more.rad",
        text: Some(b"trim 1 1 1 5"),
    };
    let (dicts, _) = read(RadFiles {
        named: Some(lines),
        ..RadFiles::default()
    })
    .unwrap();
    assert_eq!(dicts[0].get(b"light"), b"5");
    let missing = RadFile {
        name: "gone.rad",
        text: None,
    };
    let (dicts, warnings) = read(RadFiles {
        named: Some(missing),
        ..RadFiles::default()
    })
    .unwrap();
    assert!(dicts.is_empty());
    assert_eq!(
        warnings,
        [LightWarning::RadlightsUnreadable {
            name: "gone.rad".to_owned()
        }]
    );
}
