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

use qs_bsp::BspFormat;
use qs_commands::Session;
use qs_map::MapFile;
use qs_map_edit::testing::level_bsp;
use qs_map_edit::{EntityIndex, EntityProblem, MAP_FIX, MAP_ISSUES, MapIssue, MapIssues, QuickFix};
use serde_json::json;

use super::{CHECKLIST, Lump, Pointfile, Release, Shipped, Sky, Title};
use crate::map::compile::tests::{Context, open};

/// A level, as its text gives it: the ordinary case passes every check of RELEASE-2.
struct Level {
    /// The world's keys.
    world: Vec<(&'static str, &'static str)>,
    /// The other entities, each its keys.
    entities: Vec<Vec<(&'static str, &'static str)>>,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            world: vec![("message", "The Test"), ("sounds", "2")],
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

    /// The checklist's issues of it, with `shipped` released with it and `pointfile`.
    fn problems(&self, shipped: Option<Shipped>, pointfile: Pointfile) -> Vec<EntityProblem> {
        let release = Release {
            shipped,
            pointfile,
            name: "test".to_owned(),
            played: BspFormat::Quake,
        };
        release.problems(&MapFile::parse(self.text().as_bytes()).unwrap())
    }

    /// The checklist's messages of it alone, no BSP released with it.
    fn alone(&self) -> Vec<String> {
        self.problems(None, Pointfile::Absent)
            .into_iter()
            .map(|problem| problem.message)
            .collect()
    }
}

/// A released BSP with lighting, visibility and one sky of 256 by 128: the ordinary case.
fn shipped() -> Shipped {
    Shipped {
        lighting: Lump::Held,
        visibility: Lump::Held,
        skies: vec![sky("sky1", 256, 128)],
    }
}

fn sky(name: &str, width: u32, height: u32) -> Sky {
    Sky {
        name: name.to_owned(),
        size: [width, height],
    }
}

/// The messages `shipped` gives with `pointfile`.
fn messages(shipped: &Shipped, pointfile: Pointfile) -> Vec<String> {
    shipped
        .problems(pointfile)
        .into_iter()
        .map(|problem| problem.message)
        .collect()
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

// spec RELEASE-2.1, RELEASE-2.2, RELEASE-2.3, RELEASE-2.4: a level with an intermission camera,
// an entity left out of a skill, a music track and a title has none of the checklist's issues,
// and with a lit, vised BSP of one sky of 256 by 128 released with it none at all
#[test]
fn a_level_ready_for_release_has_no_issue() {
    let level = Level::default();
    assert_eq!(level.alone(), Vec::<String>::new());
    assert!(
        level
            .problems(Some(shipped()), Pointfile::Absent)
            .is_empty()
    );
}

// spec RELEASE-1.1: with no BSP released with the map, none of the BSP's checks is made
#[test]
fn no_bsp_released_checks_nothing_of_one() {
    let found = Level::default().alone();
    assert!(
        !has(&found, LIGHTMAP) && !has(&found, VIS) && !has(&found, SKY),
        "{found:?}"
    );
}

// spec RELEASE-1.2: a released BSP with an empty lighting lump is an issue, one with lighting is
// not
#[test]
fn a_bsp_with_no_lightmap_data_is_an_issue() {
    let unlit = Shipped {
        lighting: Lump::Empty,
        ..shipped()
    };
    let found = messages(&unlit, Pointfile::Absent);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(LIGHTMAP) && found[0].contains("full brightness"));
    assert!(messages(&shipped(), Pointfile::Absent).is_empty());
}

// spec RELEASE-1.3: a released BSP with an empty visibility lump is an issue, which says the map
// leaks when its pointfile is beside it; one with visibility is not, pointfile or not
#[test]
fn a_bsp_with_no_vis_data_is_an_issue_and_says_when_it_leaks() {
    let unvised = Shipped {
        visibility: Lump::Empty,
        ..shipped()
    };
    let sealed = messages(&unvised, Pointfile::Absent);
    assert_eq!(sealed.len(), 1, "{sealed:?}");
    assert!(has(&sealed, VIS) && !has(&sealed, LEAKS), "{sealed:?}");
    let leaks = messages(&unvised, Pointfile::Beside);
    assert!(has(&leaks, VIS) && has(&leaks, LEAKS), "{leaks:?}");
    assert!(messages(&shipped(), Pointfile::Beside).is_empty());
}

// spec RELEASE-1.4: more than one sky texture, or one of another size than 256 by 128, is an
// issue naming them; one sky of 256 by 128, or none, is not
#[test]
fn the_sky_textures_are_checked() {
    let with = |skies: Vec<Sky>| messages(&Shipped { skies, ..shipped() }, Pointfile::Absent);
    assert!(with(vec![sky("sky1", 256, 128)]).is_empty());
    assert!(with(Vec::new()).is_empty(), "no sky");
    let two = with(vec![sky("sky1", 256, 128), sky("SKY2", 256, 128)]);
    assert_eq!(two.len(), 1, "{two:?}");
    assert!(
        two[0].starts_with("the map's released BSP has 2 sky textures (sky1, SKY2)"),
        "{two:?}"
    );
    let odd = with(vec![sky("sky3", 128, 128)]);
    assert_eq!(odd.len(), 1, "{odd:?}");
    assert!(
        odd[0].contains("1 sky texture (sky3), not 256 by 128: sky3 is 128 by 128"),
        "{odd:?}"
    );
    assert!(has(&two, SKY) && has(&odd, SKY));
}

// spec RELEASE-1.4: the skies are the texture slots the world model's surfaces use whose names
// begin with sky in any case, each once, with the size the BSP gives them
#[test]
fn the_skies_are_read_from_the_world_models_surfaces() {
    let read = Shipped::read(&level_bsp(&["sky1", "wall", "SKYB"]), BspFormat::Quake).unwrap();
    assert_eq!(read.skies, vec![sky("sky1", 16, 16), sky("SKYB", 16, 16)]);
    assert_eq!((read.lighting, read.visibility), (Lump::Empty, Lump::Empty));
    assert!(Shipped::read(b"not a BSP", BspFormat::Quake).is_none());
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
        level.problems(None, Pointfile::Absent)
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
        pointfile: Pointfile::Absent,
        name: "e9m9".to_owned(),
        played: BspFormat::Quake,
    };
    let mut level = Level::default();
    level.world.retain(|(key, _)| *key != "message");
    let found = release.problems(&MapFile::parse(level.text().as_bytes()).unwrap());
    assert_eq!(
        found[0].fix,
        Some(QuickFix::SetKey {
            entity: EntityIndex::new(0),
            key: "message".to_owned(),
            value: "e9m9".to_owned(),
        })
    );
}

// spec RELEASE-2.4: the title is read through ED_NewString's escapes, then with each byte's
// colour bit cleared: a newline or carriage return is a space, and a byte of 128 ends the title
#[test]
fn a_title_is_read_as_ironwail_reads_it() {
    assert!(Title(b" \n\r ").is_blank());
    assert!(
        Title(&[0xa0, 0x8a]).is_blank(),
        "coloured spaces and newlines"
    );
    assert!(Title(&[b' ', 0x80, b'A']).is_blank(), "a 128 ends it");
    assert!(!Title(&[0xc1]).is_blank(), "a coloured A");
    assert!(Title(b"\\n").is_blank(), "ED_NewString's newline");
    assert!(
        Title(b"\\\\n").is_blank(),
        "a backslash and a backslash read as one, then n: a newline once sanitized"
    );
    assert!(
        !Title(b"\\x").is_blank(),
        "a backslash and x read as a backslash"
    );
}

// spec RELEASE-1.1, RELEASE-2.1, RELEASE-2.2, RELEASE-2.3, RELEASE-2.4: every issue of the
// checklist says the checklist's phrase, which tells them from map.issues's others
#[test]
fn every_issue_names_the_checklist() {
    let level = Level {
        world: Vec::new(),
        entities: Vec::new(),
    };
    let bare = Shipped {
        lighting: Lump::Empty,
        visibility: Lump::Empty,
        skies: vec![sky("sky1", 1, 1), sky("sky2", 1, 1)],
    };
    let found = level.problems(Some(bare), Pointfile::Beside);
    assert_eq!(found.len(), 7, "{found:?}");
    for problem in found {
        assert!(problem.message.contains(CHECKLIST), "{}", problem.message);
    }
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
fn found(session: &mut Session<Context>) -> Vec<String> {
    issues(session)
        .into_iter()
        .map(|issue| issue.message)
        .collect()
}

// spec RELEASE-1.1, RELEASE-1.2, RELEASE-1.3, RELEASE-1.4: through the workbench, map.issues reads
// the BSP of the map's name beside it, again when the file changes: one qbsp alone wrote has
// neither lightmap nor vis data, its pointfile beside it says it leaks, its skies are its own,
// and one lit and vised has neither of those issues
#[test]
fn map_issues_reads_the_bsp_beside_the_map() {
    let path = level_folder("bsp", &Level::default());
    let mut session = open(&path);
    let none = found(&mut session);
    assert!(!has(&none, CHECKLIST), "no BSP yet: {none:?}");
    std::fs::write(path.with_extension("bsp"), level_bsp(&["sky1", "sky2"])).unwrap();
    let compiled = found(&mut session);
    assert!(
        has(&compiled, LIGHTMAP) && has(&compiled, VIS) && !has(&compiled, LEAKS),
        "{compiled:?}"
    );
    assert!(
        has(&compiled, "2 sky textures (sky1, sky2)"),
        "{compiled:?}"
    );
    std::fs::write(path.with_extension("pts"), b"0 0 0\n").unwrap();
    assert!(has(&found(&mut session), LEAKS));
    let lit = with_lumps(level_bsp(&["wall", "sky1"]), Lump::Held, Lump::Held);
    std::fs::write(path.with_extension("bsp"), lit).unwrap();
    let ready = found(&mut session);
    assert!(
        !has(&ready, LIGHTMAP) && !has(&ready, VIS),
        "read again once changed: {ready:?}"
    );
    assert!(
        has(&ready, "1 sky texture (sky1), not 256 by 128"),
        "{ready:?}"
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

// spec RELEASE-2.7: under Hexen II an entity left out of a skill by Hexen II's flags tells the skills
// apart; Quake's flags are its classes', and tell nothing
#[test]
fn a_hexen2_level_is_counted_with_hexen2s_skill_flags() {
    let release = Release {
        shipped: None,
        pointfile: Pointfile::Absent,
        name: "h2test".to_owned(),
        played: BspFormat::Hexen2,
    };
    let problems = |flags: &'static str| {
        let mut level = Level::default();
        level.entities[2] = vec![("classname", "monster_archer"), ("spawnflags", flags)];
        let map = MapFile::parse(level.text().as_bytes()).unwrap();
        let problems = release.problems(&map).into_iter();
        problems.map(|problem| problem.message).collect::<Vec<_>>()
    };
    for flags in ["4096", "8192", "16384", "12288"] {
        assert!(!has(&problems(flags), SKILLS), "{flags}");
    }
    for flags in ["0", "256", "512", "1024", "28672"] {
        assert!(has(&problems(flags), SKILLS), "{flags}");
    }
    assert!(has(&problems("0"), "4096, 8192 or 16384"));
}

// spec RELEASE-2.6: under Hexen II a world that names a song by `MIDI`, or a track by `CD`, in any case,
// has music; `sounds` gives it none, and the fix names a song
#[test]
fn a_hexen2_level_has_the_music_its_engine_reads() {
    let music = |world: &[(&'static str, &'static str)]| {
        let release = Release {
            shipped: None,
            pointfile: Pointfile::Absent,
            name: "h2test".to_owned(),
            played: BspFormat::Hexen2,
        };
        let mut level = Level::default();
        level.world.retain(|(key, _)| *key != "sounds");
        level.world.extend_from_slice(world);
        let map = MapFile::parse(level.text().as_bytes()).unwrap();
        (release.problems(&map).into_iter())
            .filter(|problem| problem.message.contains("music"))
            .collect::<Vec<_>>()
    };
    for world in [("MIDI", "casa1"), ("midi", "egyp3"), ("CD", "2")] {
        assert!(music(&[world]).is_empty(), "{world:?}");
    }
    for world in [&[][..], &[("sounds", "4")], &[("CD", "0")], &[("MIDI", "")]] {
        let found = music(world);
        assert_eq!(found.len(), 1, "{world:?}: {found:?}");
        assert_eq!(
            found[0].fix,
            Some(QuickFix::SetKey {
                entity: EntityIndex::new(0),
                key: "MIDI".to_owned(),
                value: "casa1".to_owned(),
            })
        );
    }
}

// spec RELEASE-2.5: under Hexen II a world with a `netname`, or a `message` that is a line of
// strings.txt by number, has a title; one with neither is an issue whose fix sets `netname`
#[test]
fn a_hexen2_title_is_its_netname_or_a_line_of_strings() {
    let problems = |world: &[(&'static str, &'static str)]| {
        let release = Release {
            shipped: None,
            pointfile: Pointfile::Absent,
            name: "h2test".to_owned(),
            played: BspFormat::Hexen2,
        };
        let mut level = Level::default();
        level.world.retain(|(key, _)| *key != "message");
        level.world.extend_from_slice(world);
        release.problems(&MapFile::parse(level.text().as_bytes()).unwrap())
    };
    for world in [&[("netname", "The Keep")][..], &[("message", "12")][..]] {
        let found = problems(world);
        assert!(
            !found.iter().any(|problem| problem.message.contains(TITLE)),
            "{world:?}: {found:?}"
        );
    }
    for world in [
        &[][..],
        &[("message", "The Keep")][..],
        &[("netname", " ")][..],
    ] {
        let found: Vec<_> = problems(world)
            .into_iter()
            .filter(|problem| problem.message.contains(TITLE))
            .collect();
        assert_eq!(found.len(), 1, "{world:?}");
        assert_eq!(
            found[0].fix,
            Some(QuickFix::SetKey {
                entity: EntityIndex::new(0),
                key: "netname".to_owned(),
                value: "h2test".to_owned(),
            })
        );
    }
}
