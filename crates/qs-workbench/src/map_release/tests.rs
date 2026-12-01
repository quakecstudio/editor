// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or panic is a failed test, and the sizes are small"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

use qs_commands::Session;
use qs_map::MapFile;
use qs_map_edit::testing::level_bsp;
use qs_map_edit::textures::TextureSources;
use qs_map_edit::{EntityIndex, MAP_FIX, MAP_ISSUES, MapIssue, MapIssues, QuickFix};
use qs_wad::WAD_TYP_MIPTEX;
use qs_wad::write::WadBuilder;
use serde_json::json;

use super::{Lump, Pointfile, Release, Shipped};
use crate::map_compile::tests::{Context, open};

/// A level, as its text gives it: the ordinary case passes every check of the checklist.
struct Level {
    /// The world's keys.
    world: Vec<(&'static str, &'static str)>,
    /// The sky textures, each on a brush of its own in the world.
    skies: Vec<&'static str>,
    /// The other entities, each its keys.
    entities: Vec<Vec<(&'static str, &'static str)>>,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            world: vec![("message", "The Test"), ("sounds", "2")],
            skies: vec!["sky1"],
            entities: vec![
                vec![("classname", "info_player_start"), ("origin", "0 0 24")],
                vec![("classname", "info_intermission"), ("origin", "0 0 64")],
                vec![
                    ("classname", "monster_ogre"),
                    ("origin", "64 0 24"),
                    ("spawnflags", "256"),
                ],
            ],
        }
    }
}

impl Level {
    /// Its `.map` text.
    fn text(&self) -> String {
        let mut out = String::from("{\n\"classname\" \"worldspawn\"\n");
        for (key, value) in &self.world {
            _ = writeln!(out, "\"{key}\" \"{value}\"");
        }
        for (i, sky) in self.skies.iter().enumerate() {
            let low = i * 64;
            let high = low + 32;
            _ = writeln!(
                out,
                "{{\n( {low} 0 0 ) ( {low} 1 0 ) ( {low} 0 1 ) {sky} 0 0 0 1 1\n\
                 ( {high} 0 0 ) ( {high} 0 1 ) ( {high} 1 0 ) {sky} 0 0 0 1 1\n\
                 ( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) {sky} 0 0 0 1 1\n\
                 ( 0 32 0 ) ( 1 32 0 ) ( 0 32 1 ) {sky} 0 0 0 1 1\n\
                 ( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) {sky} 0 0 0 1 1\n\
                 ( 0 0 32 ) ( 0 1 32 ) ( 1 0 32 ) {sky} 0 0 0 1 1\n}}"
            );
        }
        out.push_str("}\n");
        for entity in &self.entities {
            out.push_str("{\n");
            for (key, value) in entity {
                _ = writeln!(out, "\"{key}\" \"{value}\"");
            }
            out.push_str("}\n");
        }
        out
    }

    /// Its map.
    fn map(&self) -> MapFile {
        MapFile::parse(self.text().as_bytes()).unwrap()
    }

    /// The checklist's messages of it, with `shipped` beside it and its textures in `sources`.
    fn messages(&self, shipped: Option<Shipped>, sources: &TextureSources) -> Vec<String> {
        let release = Release {
            shipped,
            name: "test".to_owned(),
        };
        release
            .problems(&self.map(), sources)
            .into_iter()
            .map(|problem| problem.message)
            .collect()
    }

    /// The checklist's messages of it alone, no BSP beside it and no WAD.
    fn alone(&self) -> Vec<String> {
        self.messages(None, &TextureSources::default())
    }
}

/// A miptex lump of `name`, `width` by `height`, its pixels index 1.
fn miptex(name: &str, width: u32, height: u32) -> Vec<u8> {
    let mut lump = name.as_bytes().to_vec();
    lump.resize(16, 0);
    let area = width * height;
    lump.extend_from_slice(&width.to_le_bytes());
    lump.extend_from_slice(&height.to_le_bytes());
    let mut offset = 40_u32;
    for level in 0..4 {
        lump.extend_from_slice(&offset.to_le_bytes());
        offset += area >> (2 * level);
    }
    lump.resize(offset as usize, 1);
    lump
}

/// Texture sources of one WAD holding `textures`, each a name and a size.
fn sources(textures: &[(&str, u32, u32)]) -> TextureSources {
    let mut builder = WadBuilder::new();
    for &(name, width, height) in textures {
        builder
            .add(name.as_bytes(), WAD_TYP_MIPTEX, miptex(name, width, height))
            .unwrap();
    }
    TextureSources::from_files(
        vec![("test.wad".to_owned(), builder.to_bytes().unwrap())],
        None,
        None,
    )
}

/// Whether one message of `messages` holds `text`.
fn has(messages: &[String], text: &str) -> bool {
    messages.iter().any(|message| message.contains(text))
}

const LIGHTMAP: &str = "no lightmap data";
const VIS: &str = "no vis data";
const LEAKS: &str = "the map leaks";
const INTERMISSION: &str = "no info_intermission";
const SKILLS: &str = "every skill spawns the same entities";
const NO_TRACK: &str = "no music track";
const BAD_TRACK: &str = "music track is";
const TITLE: &str = "no title";
const SKY: &str = "sky texture";

// spec RELEASE-2.1, RELEASE-2.2, RELEASE-2.3, RELEASE-2.4, RELEASE-2.5: a level with an
// intermission camera, an entity left out of a skill, a music track, a title and one sky
// texture of 256 by 128 has none of the checklist's issues
#[test]
fn a_level_ready_for_release_has_no_issue() {
    let level = Level::default();
    assert_eq!(level.alone(), Vec::<String>::new());
    assert_eq!(
        level.messages(None, &sources(&[("sky1", 256, 128)])),
        Vec::<String>::new()
    );
}

// spec RELEASE-1.1: with no BSP released beside the map, neither the light nor the vis check is
// made
#[test]
fn no_bsp_beside_the_map_checks_no_light_or_vis() {
    let found = Level::default().alone();
    assert!(!has(&found, LIGHTMAP) && !has(&found, VIS), "{found:?}");
}

// spec RELEASE-1.2: a released BSP with an empty lighting lump is an issue, one with lighting is
// not
#[test]
fn a_bsp_with_no_lightmap_data_is_an_issue() {
    let level = Level::default();
    let shipped = |lighting| Shipped {
        lighting,
        visibility: Lump::Held,
        pointfile: Pointfile::Absent,
    };
    let found = level.messages(Some(shipped(Lump::Empty)), &TextureSources::default());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(LIGHTMAP) && found[0].contains("full brightness"));
    assert!(
        level
            .messages(Some(shipped(Lump::Held)), &TextureSources::default())
            .is_empty()
    );
}

// spec RELEASE-1.3: a released BSP with an empty visibility lump is an issue, which says the map
// leaks when its pointfile is beside it; one with visibility is not
#[test]
fn a_bsp_with_no_vis_data_is_an_issue_and_says_when_it_leaks() {
    let level = Level::default();
    let shipped = |visibility, pointfile| Shipped {
        lighting: Lump::Held,
        visibility,
        pointfile,
    };
    let none = TextureSources::default();
    let sealed = level.messages(Some(shipped(Lump::Empty, Pointfile::Absent)), &none);
    assert_eq!(sealed.len(), 1, "{sealed:?}");
    assert!(has(&sealed, VIS) && !has(&sealed, LEAKS), "{sealed:?}");
    let leaks = level.messages(Some(shipped(Lump::Empty, Pointfile::Beside)), &none);
    assert!(has(&leaks, VIS) && has(&leaks, LEAKS), "{leaks:?}");
    assert!(
        level
            .messages(Some(shipped(Lump::Held, Pointfile::Beside)), &none)
            .is_empty()
    );
}

// spec RELEASE-2.1: a map with no info_intermission is an issue
#[test]
fn no_intermission_camera_is_an_issue() {
    let mut level = Level::default();
    level.entities.remove(1);
    assert_eq!(level.alone().len(), 1);
    assert!(has(&level.alone(), INTERMISSION));
}

// spec RELEASE-2.2: the same entities on every skill with nothing setting the skill is an
// issue; an entity left out of any one skill, or a skill setter, is enough; the spawnflags are
// read as a number made an integer, and a changelevel is no setter
#[test]
fn the_same_entities_on_every_skill_is_an_issue() {
    let with = |entity: Vec<(&'static str, &'static str)>| {
        let mut level = Level::default();
        level.entities[2] = entity;
        has(&level.alone(), SKILLS)
    };
    let ogre = |flags: &'static str| vec![("classname", "monster_ogre"), ("spawnflags", flags)];
    assert!(with(vec![("classname", "monster_ogre")]), "no spawnflags");
    assert!(with(ogre("2048")), "not in deathmatch is no skill");
    assert!(with(ogre("1792")), "out of all three skills alike");
    for flags in ["256", "512", "1024", "512.9", "768"] {
        assert!(!with(ogre(flags)), "{flags}");
    }
    assert!(with(ogre("abc")), "not a number is 0");
    for setter in ["trigger_setskill", "target_setskill"] {
        assert!(!with(vec![("classname", setter)]), "{setter}");
    }
    for message in ["skill 2", "skill-1", "skill  +3", "skill\t0 x"] {
        assert!(
            !with(vec![("classname", "info_command"), ("message", message)]),
            "{message}"
        );
    }
    for message in ["skill", "skill x", "skills 2", " skill 2", "map e1m1"] {
        assert!(
            with(vec![("classname", "info_command"), ("message", message)]),
            "{message}"
        );
    }
    assert!(with(vec![("classname", "info_command")]), "no message");
    assert!(
        with(vec![
            ("classname", "trigger_changelevel"),
            ("message", "skill 2")
        ]),
        "a changelevel is no setter"
    );
    assert!(
        with(vec![("spawnflags", "256")]),
        "no classname is not counted"
    );
}

// spec RELEASE-2.3: no music track, or one below 2 or above 255, is an issue whose fix sets the
// first music track; 2 and 255 are not
#[test]
fn the_music_track_is_checked() {
    let with = |sounds: Option<&'static str>| {
        let mut level = Level::default();
        level.world.retain(|(key, _)| *key != "sounds");
        if let Some(sounds) = sounds {
            level.world.push(("sounds", sounds));
        }
        let release = Release {
            shipped: None,
            name: "test".to_owned(),
        };
        release.problems(&level.map(), &TextureSources::default())
    };
    for (sounds, text) in [
        (None, NO_TRACK),
        (Some("0"), NO_TRACK),
        (Some("x"), NO_TRACK),
        (Some("1"), BAD_TRACK),
        (Some("-3"), BAD_TRACK),
        (Some("256"), BAD_TRACK),
    ] {
        let found = with(sounds);
        assert_eq!(found.len(), 1, "{sounds:?}: {found:?}");
        assert!(found[0].message.contains(text), "{sounds:?}: {found:?}");
        assert_eq!(found[0].entity, Some(EntityIndex::new(0)));
        assert_eq!(
            found[0].fix,
            Some(QuickFix::SetKey {
                entity: EntityIndex::new(0),
                key: "sounds".to_owned(),
                value: "2".to_owned(),
            })
        );
    }
    for sounds in ["2", "255", "255.9", "7"] {
        assert!(with(Some(sounds)).is_empty(), "{sounds}");
    }
}

// spec RELEASE-2.4: a title Mod_SanitizeMapDescription leaves empty is an issue whose fix sets
// the map's name
#[test]
fn a_map_with_no_title_is_an_issue() {
    let with = |message: Option<&'static str>| {
        let mut level = Level::default();
        level.world.retain(|(key, _)| *key != "message");
        if let Some(message) = message {
            level.world.push(("message", message));
        }
        level.alone()
    };
    for message in [None, Some(""), Some("   "), Some("\\n \\n")] {
        let found = with(message);
        assert_eq!(found.len(), 1, "{message:?}: {found:?}");
        assert!(found[0].contains(TITLE), "{message:?}: {found:?}");
    }
    for message in ["A", " \\n x", "\\"] {
        assert!(with(Some(message)).is_empty(), "{message}");
    }
    let release = Release {
        shipped: None,
        name: "e9m9".to_owned(),
    };
    let mut level = Level::default();
    level.world.retain(|(key, _)| *key != "message");
    let found = release.problems(&level.map(), &TextureSources::default());
    assert_eq!(
        found[0].fix,
        Some(QuickFix::SetKey {
            entity: EntityIndex::new(0),
            key: "message".to_owned(),
            value: "e9m9".to_owned(),
        })
    );
}

// spec RELEASE-2.4: the title's bytes are read with their colour bit cleared: a newline or
// carriage return is a space, and a byte of 128 ends the title
#[test]
fn a_title_is_read_as_ironwail_sanitizes_it() {
    use super::Title;
    assert!(Title(b" \n\r ").is_blank());
    assert!(
        Title(&[0xa0, 0x8a]).is_blank(),
        "coloured spaces and newlines"
    );
    assert!(Title(&[b' ', 0x80, b'A']).is_blank(), "a 128 ends it");
    assert!(!Title(&[0xc1]).is_blank(), "a coloured A");
    assert!(!Title(b"\\x").is_blank(), "a backslash not before n");
}

// spec RELEASE-2.5: more than one sky texture, counted once in any case, or one of another size
// than 256 by 128 is an issue; a sky no WAD holds has no size to check
#[test]
fn the_sky_textures_are_checked() {
    let with = |skies: Vec<&'static str>, textures: &[(&str, u32, u32)]| {
        let level = Level {
            skies,
            ..Level::default()
        };
        level.messages(None, &sources(textures))
    };
    let square = [("sky1", 256, 128), ("sky2", 256, 128), ("sky3", 128, 128)];
    assert!(with(vec!["sky1"], &square).is_empty());
    assert!(
        with(vec!["sky1", "SKY1"], &square).is_empty(),
        "one name in any case"
    );
    assert!(with(vec![], &square).is_empty(), "no sky");
    assert!(with(vec!["skyfoo"], &[]).is_empty(), "no size to check");
    assert!(
        with(vec!["wall"], &[("wall", 64, 64)]).is_empty(),
        "not a sky"
    );
    let two = with(vec!["sky1", "sky2"], &square);
    assert_eq!(two.len(), 1, "{two:?}");
    assert!(two[0].starts_with("2 sky textures (sky1, sky2)"), "{two:?}");
    let odd = with(vec!["Sky3"], &square);
    assert_eq!(odd.len(), 1, "{odd:?}");
    assert!(
        odd[0].starts_with("1 sky texture (sky3), not 256 by 128: sky3 is 128 by 128"),
        "{odd:?}"
    );
    assert!(has(&odd, SKY));
}

/// The BSP `bsp` with its visibility and lighting lumps each pointed at the first bytes of the
/// entity lump when `held`, so each holds something.
fn with_lumps(mut bsp: Vec<u8>, visibility: Lump, lighting: Lump) -> Vec<u8> {
    const VISIBILITY: usize = 4;
    const LIGHTING: usize = 8;
    let entities = bsp[4..8].to_vec();
    for (lump, held) in [(VISIBILITY, visibility), (LIGHTING, lighting)] {
        if held == Lump::Held {
            let at = 4 + lump * 8;
            bsp[at..at + 4].copy_from_slice(&entities);
            bsp[at + 4..at + 8].copy_from_slice(&4_i32.to_le_bytes());
        }
    }
    bsp
}

/// A folder of its own for `name`, with the level's map in it; the map's path.
fn level_folder(name: &str, level: &Level) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-wb-release-{name}-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("level.map");
    std::fs::write(&path, level.text()).unwrap();
    path
}

fn issues(session: &mut Session<Context>) -> Vec<MapIssue> {
    let found: MapIssues =
        serde_json::from_value(session.execute(MAP_ISSUES, json!({})).unwrap()).unwrap();
    found.issues
}

/// The messages of the issues `map.issues` gives.
fn messages(session: &mut Session<Context>) -> Vec<String> {
    issues(session)
        .into_iter()
        .map(|issue| issue.message)
        .collect()
}

// spec RELEASE-1.1, RELEASE-1.2, RELEASE-1.3: through the workbench, map.issues reads the BSP of
// the map's name beside it: one qbsp alone wrote has neither lightmap nor vis data, its
// pointfile beside it says it leaks, and one with both has neither issue
#[test]
fn map_issues_reads_the_bsp_beside_the_map() {
    let path = level_folder("bsp", &Level::default());
    let mut session = open(&path);
    let found = messages(&mut session);
    assert!(
        !has(&found, LIGHTMAP) && !has(&found, VIS),
        "no BSP yet: {found:?}"
    );
    let bsp = level_bsp(&["wall"]);
    std::fs::write(path.with_extension("bsp"), &bsp).unwrap();
    let found = messages(&mut session);
    assert!(
        has(&found, LIGHTMAP) && has(&found, VIS) && !has(&found, LEAKS),
        "{found:?}"
    );
    std::fs::write(path.with_extension("pts"), b"0 0 0\n").unwrap();
    let found = messages(&mut session);
    assert!(has(&found, LEAKS), "{found:?}");
    std::fs::write(
        path.with_extension("bsp"),
        with_lumps(bsp, Lump::Held, Lump::Held),
    )
    .unwrap();
    let found = messages(&mut session);
    assert!(
        !has(&found, LIGHTMAP) && !has(&found, VIS),
        "lit and vised: {found:?}"
    );
}

// spec RELEASE-2.3, RELEASE-2.4: through the workbench, map.issues gives the track and title
// issues of the world with their fixes, and each fix puts its issue right
#[test]
fn map_issues_fixes_the_track_and_the_title() {
    let mut level = Level::default();
    level.world.clear();
    let path = level_folder("fixes", &level);
    let mut session = open(&path);
    for name in [NO_TRACK, TITLE] {
        let fix = issues(&mut session)
            .into_iter()
            .find(|issue| issue.message.contains(name))
            .and_then(|issue| issue.fix)
            .unwrap_or_else(|| panic!("{name}"));
        session.execute(MAP_FIX, json!({ "fix": fix })).unwrap();
        assert!(
            !issues(&mut session)
                .iter()
                .any(|issue| issue.message.contains(name)),
            "{name} fixed"
        );
    }
    let world = &session.context().workbench.map().unwrap().file().entities[0];
    assert_eq!(world.value(b"message"), Some(&b"level"[..]));
    assert_eq!(world.value(b"sounds"), Some(&b"2"[..]));
}
