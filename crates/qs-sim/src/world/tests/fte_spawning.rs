// SPDX-License-Identifier: GPL-3.0-or-later

//! How a level starts under FTEQW (FTEBI-49). What FTE's dedicated server can show is in
//! `docs/spec/vectors/fte-server/spawning.qc` and `checking.qc`.

use std::rc::Rc;

use qc_builtins::info::InfoTable;
use qc_builtins::system::{Host, MemorySystem};
use qc_edict::EdictNumber;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_types::Slot;
use qc_vm::convert::double_to_float;
use qs_bsp::Bsp;
use qs_bytes::crc::crc_block;

use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{Running, compile_for_fteqw, ledge, quake_on};
use crate::fixtures::bsp;
use crate::messages::{Message, Overflow};
use crate::world::EditError;
use crate::world::MapPlace;
use crate::world::quakeworld::tests::{checked_models, quake_world_progs_with, settled_with};
use crate::{LoadOptions, World, WorldError};

const BUILTINS: &str = "void(string s, ...) print = #339;\n\
    string(float n) ftos = #26;\n\
    float(string name) cvar = #45;\n\
    void(entity e) remove = #15;\n\
    .float number;\n\
    void() thing = { print(\"thing \", ftos(self.number), \"\\n\"); };\n";

/// Settings of the console, with their values.
type Settings<'a> = &'a [(&'a str, &'a str)];

/// A level: the program that runs, its entities after the world and the settings.
#[derive(Clone, Debug, Default)]
struct Level<'a> {
    source: &'a str,
    /// What `worldspawn` does.
    first: &'a str,
    world_keys: &'a str,
    entities: &'a str,
    settings: Settings<'a>,
    files: &'a [(&'a str, &'a [u8])],
    startspot: Option<&'a str>,
}

impl Level<'_> {
    fn options(&self) -> LoadOptions {
        let settings = self.settings.iter();
        LoadOptions {
            profile: quake_on(Engine::Fteqw),
            system: Some(Host::Given(Rc::new(MemorySystem::new(b"game", self.files)))),
            startspot: self.startspot.map(ToOwned::to_owned),
            settings: settings
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..LoadOptions::default()
        }
    }

    fn progs(&self) -> Vec<u8> {
        let (source, first) = (self.source, self.first);
        compile_for_fteqw(&format!(
            "{BUILTINS}{source}\nvoid() worldspawn = {{ {first} }};\n"
        ))
    }

    fn map(&self) -> Bsp<'static> {
        let (keys, entities) = (self.world_keys, self.entities);
        let lump = format!("{{\n\"classname\" \"worldspawn\"\n{keys}}}\n{entities}");
        let mut map = bsp(&ledge());
        map.entity_lump = Box::leak(lump.into_bytes().into_boxed_slice());
        map
    }

    fn load(&self, progs: &Progs<'_>) -> Result<World, WorldError> {
        World::load(
            progs,
            "test",
            &self.map(),
            Rc::new(|_: &str| None),
            self.options(),
        )
    }

    fn run(&self) -> Running {
        let progs = self.progs();
        let world = self.load(&read(&progs)).unwrap();
        Running { world, progs }
    }

    /// What the console says as the level starts.
    fn says(&self) -> String {
        said(&mut self.run().world)
    }

    /// Why the level does not start.
    fn fails(&self) -> String {
        match self.load(&read(&self.progs())) {
            Ok(_) => String::new(),
            Err(error) => error.to_string(),
        }
    }
}

fn read(progs: &[u8]) -> Progs<'_> {
    Progs::read_with(progs, ReadOptions::UNCHECKED).unwrap()
}

fn said(world: &mut World) -> String {
    String::from_utf8(core::mem::take(&mut world.server.console_out)).unwrap()
}

/// An entity of class `thing` with this `number`, and more keys.
fn thing(number: u32, more: &str) -> String {
    format!("{{\n\"classname\" \"thing\"\n\"number\" \"{number}\"\n{more}}}\n")
}

/// A file of entities whose one thing has `number`.
fn file(number: u32) -> Vec<u8> {
    format!(
        "{{\n\"classname\" \"worldspawn\"\n}}\n{}",
        thing(number, "")
    )
    .into_bytes()
}

// spec FTEBI-49.1: a file of the game's gives the map other entities
#[test]
fn a_file_has_the_entities_before_the_map() {
    let [folder, ent, edo] = [2, 3, 4].map(file);
    let own = thing(1, "");
    let level = Level {
        entities: &own,
        ..Level::default()
    };
    let played = |level: &Level<'_>| {
        let mut run = level.run();
        let info = run.world.server.builtins.engine().cvars.info();
        let sum = info.table(InfoTable::Server).value_for_key(b"*entfile");
        (said(&mut run.world), sum)
    };
    let alone = played(&level);
    assert!(alone.0.contains("thing 1\n"), "{alone:?}");
    assert!(alone.1.is_empty(), "{alone:?}");
    let in_folder = [("sv_loadentfiles_dir", "other")];
    let off = [("sv_loadentfiles", "0")];
    let files: [(&str, &[u8]); 3] = [
        ("maps/test.edo", &edo),
        ("maps/test.ent", &ent),
        ("maps/other/test.ent", &folder),
    ];
    let cases: [(usize, Settings<'_>, &str, Option<&[u8]>); 5] = [
        (1, &[], "thing 4\n", Some(&edo)),
        (2, &[], "thing 3\n", Some(&ent)),
        (3, &[], "thing 3\n", Some(&ent)),
        (3, &in_folder, "thing 2\n", Some(&folder)),
        (3, &off, "thing 1\n", None),
    ];
    for (count, settings, expected, file) in cases {
        let (printed, sum) = played(&Level {
            files: files.get(..count).unwrap(),
            settings,
            ..level.clone()
        });
        assert!(
            printed.contains(expected),
            "{count} {settings:?}: {printed}"
        );
        let expected = file.map_or_default(|file| crc_block(file).to_string());
        assert_eq!(sum, expected.as_bytes(), "{count} {settings:?}");
    }
}

// spec FTEBI-49.2: `coop` goes before `deathmatch`, and the settings stay
#[test]
fn a_program_is_told_how_the_level_is_played() {
    let first = "print(ftos(coop), ftos(deathmatch), \" \", ftos(cvar(\"deathmatch\")), \"\\n\");";
    for (coop, deathmatch, said) in [
        ("0", "2", "02 2\n"),
        ("1", "1", "10 1\n"),
        ("0", "0", "00 0\n"),
    ] {
        let printed = Level {
            first,
            settings: &[("coop", coop), ("deathmatch", deathmatch)],
            ..Level::default()
        }
        .says();
        assert!(printed.contains(said), "{coop} {deathmatch}: {printed}");
    }
}

// spec FTEBI-49.2: a program of QuakeWorld's runs `initents`, `StartFrame` and then its entities,
// and finds the same globals
#[test]
fn a_quakeworld_program_starts_before_its_entities() {
    let source = "void(string a, string b, string c, string d) say = #339;\n\
        string(float n) ftos = #26;\n\
        float deathmatch; float coop; float begun;\n\
        void() initents = { local string c, d; c = ftos(coop); d = ftos(deathmatch); say(\"init \", c, d, \"\\n\"); };\n\
        void() StartFrame = { if (!begun) say(\"fr\", \"am\", \"e\", \"\\n\"); begun = 1; };\n";
    let world = "local string has; has = ftos(self.items); \
         say(\"world \", self.targetname, has, \"\\n\");";
    let bytes = quake_world_progs_with(world, source);
    let progs = read(&bytes);
    let printed = |settings: &[(&str, &str)]| {
        let options = Level {
            settings,
            ..Level::default()
        }
        .options();
        let options = LoadOptions {
            profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
            ..options
        };
        said(&mut settled_with(&progs, 1, checked_models(), options))
    };
    let coop = printed(&[("coop", "1"), ("deathmatch", "1")]);
    assert!(coop.contains("init 10\nframe\nworld 0\n"), "{coop}");
    let deathmatch = printed(&[("deathmatch", "3")]);
    assert!(deathmatch.contains("init 03\n"), "{deathmatch}");
    // spec FTEBI-49.10: the marks of MVDSV on the world
    let imitated = printed(&[("pr_imitatemvdsv", "1")]);
    assert!(imitated.contains("world mvdsv103\n"), "{imitated}");
}

// spec FTEBI-49.3: what is no entity ends the level, and one that breaks off is still there
#[test]
fn a_text_that_is_no_entity_ends_the_level() {
    let wrong = format!("{}level 4\n", thing(1, ""));
    let failed = Level {
        entities: &wrong,
        ..Level::default()
    }
    .fails();
    assert!(
        failed.contains("'level' not recognised (last ent was 2)"),
        "{failed}"
    );
    let broken = "{\n\"classname\" \"thing\"\n\"number\" \"5\"\n";
    let printed = Level {
        entities: broken,
        ..Level::default()
    }
    .says();
    assert!(
        printed.contains("ED_ParseEntity: EOF without closing brace\nthing 5\n"),
        "{printed}"
    );
}

// spec FTEBI-49.3: an entity may have its number before it, as in a saved game, and the number
// means nothing
#[test]
fn an_entity_may_have_a_number() {
    let numbered = thing(7, "").replacen('{', "entity 40 {", 1);
    let entities = format!("{}{numbered}", thing(1, ""));
    let level = Level {
        entities: &entities,
        ..Level::default()
    };
    let mut run = level.run();
    let printed = said(&mut run.world);
    assert!(printed.contains("thing 1\nthing 7\n"), "{printed}");
    assert_eq!(run.world.machine.edicts().num_edicts(), 4);
    for wrong in ["entity 4 thing\n", "entity 4"] {
        let failed = Level {
            entities: wrong,
            ..Level::default()
        }
        .fails();
        assert!(failed.contains("Progs loading found"), "{failed}");
        assert!(failed.contains("not '{'"), "{failed}");
    }
}

// spec FTEBI-16.9: a map sets a field of the engine's that the program does not declare
#[test]
fn a_map_sets_a_field_of_the_engines() {
    let entity = thing(1, "\"gravity\" \"0.25\"\n\"colormod\" \"1 2 3\"\n");
    let mut run = Level {
        entities: &entity,
        settings: &[("developer", "1")],
        ..Level::default()
    }
    .run();
    let printed = said(&mut run.world);
    assert!(!printed.contains("is not a field"), "{printed}");
    let bytes = run.progs.clone();
    let progs = read(&bytes);
    let call = run.world.call(&progs);
    assert_eq!(call.progs_float(2, "gravity").to_bits(), 0.25_f32.to_bits());
    let colour = call.progs_vector(2, "colormod").get();
    assert_eq!(
        colour.map(f32::to_bits),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
}

// spec FTEBI-16.9: the client is told of second items only where the program declares them
#[test]
fn a_program_declares_its_second_items() {
    let second = |source: &str| {
        let mut run = Level {
            source,
            ..Level::default()
        }
        .run();
        let bytes = run.progs.clone();
        run.world.call(&read(&bytes)).second_items(1)
    };
    assert_eq!(second(""), None);
    assert_eq!(second(".float items2;\n"), Some(Slot::ZERO));
}

// spec FTEBI-49.4: a field that nothing has is said, and the level goes on
#[test]
fn a_wrong_value_does_not_end_the_level() {
    let entity = thing(1, "\"place\" \"nowhere\"\n");
    let printed = Level {
        source: ".float place;\n.void() called;\n..float where;\n",
        entities: &entity.replace("place", "where"),
        ..Level::default()
    }
    .says();
    assert!(
        printed.contains("Can't find field nowhere\nthing 1\n"),
        "{printed}"
    );
}

// spec FTEBI-49.5: the effects of an entity, by their names
#[test]
fn an_entity_names_its_effects() {
    let named = thing(1, "\"traileffect\" \"smoke\"\n\"emiteffect\" \"fire\"\n");
    let entities = [named.as_str(), "{\n\"classname\" \"teller\"\n}\n"].concat();
    let printed = Level {
        entities: &entities,
        source: ".float traileffectnum; .float emiteffectnum;\n\
            entity(entity e, .string f, string s) find = #18;\n\
            float(string name) particleeffectnum = #0;\n\
            void() teller = { entity e = find(world, classname, \"thing\"); \
            print(\"effects \", ftos(e.traileffectnum), \
            ftos(e.emiteffectnum), ftos(particleeffectnum(\"fire\")), \"\\n\"); };\n",
        settings: &[("developer", "1")],
        ..Level::default()
    }
    .says();
    assert!(printed.contains("effects 122\n"), "{printed}");
    assert!(!printed.contains("is not a field"), "{printed}");
}

// spec FTEBI-49.5: the names that the server reads itself
#[test]
fn some_names_are_the_servers() {
    let entity = thing(
        1,
        "\"alpha\" \"0.5\"\n\"cd\" \"7\"\n\"unheard\" \"of\"\n\"_unheard\" \"of\"\n",
    );
    let mut run = Level {
        world_keys: "\"Midi\" \"casa1\"\n\"_CD\" \"5\"\n\"fog\" \"1\"\n\"sky\" \"dusk\"\n",
        entities: &entity,
        settings: &[("developer", "1")],
        ..Level::default()
    }
    .run();
    let messages = &run.world.server.messages;
    let music = &messages.hexen2.music;
    assert_eq!(
        (music.midi_name(), music.cd_track()),
        (b"casa1".as_slice(), 5)
    );
    let printed = said(&mut run.world);
    assert_eq!(printed.matches("is not a field").count(), 2, "{printed}");
    assert!(printed.contains("'unheard' is not a field"), "{printed}");
    assert!(printed.contains("'cd' is not a field"), "{printed}");
}

// spec FTEBI-16.9: a static entity and a baseline show as much as the field `alpha` says
#[test]
fn a_models_alpha_reaches_the_client() {
    let signon = |alpha: &str| {
        let entities =
            format!("{{\n\"classname\" \"misc_model\"\n\"model\" \"progs/tree.mdl\"\n{alpha}}}\n");
        let run = Level {
            entities: &entities,
            ..Level::default()
        }
        .run();
        run.world.server.messages.signon.bytes().to_vec()
    };
    let (plain, faint) = (signon(""), signon("\"alpha\" \"0.5\"\n"));
    // `ENTALPHA_ENCODE(0.5)` (NET-6.8).
    let half = 128;
    assert!(!plain.contains(&half), "{plain:?}");
    assert!(faint.contains(&half), "{faint:?}");
}

// spec FTEBI-49.5: a program may give the world its music too
#[test]
fn a_program_reads_the_worlds_music() {
    let run = Level {
        source: "float(entity e, string s) parseentitydata = #0;\n",
        first: "parseentitydata(self, \"{\\n\\\"midi\\\" \\\"casa2\\\"\\n}\");",
        ..Level::default()
    }
    .run();
    let music = &run.world.server.messages.hexen2.music;
    assert_eq!(music.midi_name(), b"casa2");
}

// spec FTEBI-49.6: which entities a skill and a kind of play leave out
#[test]
fn the_settings_leave_entities_out() {
    let entities: String = [(1, 256), (2, 512), (3, 1024), (4, 2048)]
        .into_iter()
        .map(|(number, flags)| thing(number, &format!("\"spawnflags\" \"{flags}\"\n")))
        .collect();
    let cases: [(Settings<'_>, [u32; 3]); 6] = [
        (&[("skill", "0.4")], [2, 3, 4]),
        (&[("skill", "0.5")], [1, 3, 4]),
        (&[("skill", "1.5")], [1, 3, 4]),
        (&[("skill", "1.6")], [1, 2, 4]),
        (&[("skill", "")], [1, 3, 4]),
        (&[("deathmatch", "1")], [1, 2, 3]),
    ];
    for (settings, stay) in cases {
        let printed = Level {
            entities: &entities,
            settings,
            ..Level::default()
        }
        .says();
        let lines = stay.map(|n| format!("thing {n}\n")).concat();
        assert!(printed.contains(&lines), "{settings:?}: {printed}");
        assert_eq!(printed.matches("thing").count(), stay.len(), "{printed}");
    }
}

// spec FTEBI-49.7: the function after the spawning runs once, and only for what stays
#[test]
fn a_function_runs_after_an_entity_has_spawned() {
    let entities = format!("{}{}", thing(1, ""), thing(2, ""));
    let printed = Level {
        source: "void() SV_OnEntityPreSpawnFunction = { if (self.number == 2) remove(self); \
                 else print(\"before\\n\"); };\n\
                 void() SV_OnEntityPostSpawnFunction = { print(\"after \", self.classname, \"\\n\"); };\n",
        entities: &entities,
        ..Level::default()
    }
    .says();
    let expected = "before\nafter worldspawn\nbefore\nthing 1\nafter thing\n";
    assert!(printed.contains(expected), "{printed}");
    assert_eq!(printed.matches("after").count(), 2, "{printed}");
    let gone = Level {
        source: "void() SV_OnEntityPostSpawnFunction = { print(\"after\\n\"); };\n\
                 void() leaving = { remove(self); };\n",
        entities: "{\n\"classname\" \"leaving\"\n}\n",
        ..Level::default()
    }
    .says();
    assert_eq!(gone.matches("after").count(), 1, "the world alone: {gone}");
}

// spec FTEBI-49.7: a developer is told of a function that wants parameters
#[test]
fn a_developer_is_told_of_parameters_that_nothing_gives() {
    let printed = |developer| {
        Level {
            source: "void(float a) wanting = {};\n",
            entities: "{\n\"classname\" \"wanting\"\n}\n",
            settings: &[("developer", developer)],
            ..Level::default()
        }
        .says()
    };
    let warning = "Spawn function wanting defined with unsatisfied arguments\n";
    assert!(printed("1").contains(warning));
    assert!(!printed("0").contains(warning));
}

// spec FTEBI-49.8: a model without a function becomes part of the level and leaves the entities;
// an unknown class is named once
#[test]
fn a_class_without_a_function_may_still_be_in_the_level() {
    let entities = "{\n\"classname\" \"misc_model\"\n\"mdl\" \"progs/tree.mdl\"\n\"angles\" \"0 -1 0\"\n}\n\
        {\n\"classname\" \"nobody\"\n}\n{\n\"classname\" \"nobody\"\n}\n";
    let mut run = Level {
        source: ".string mdl;\n",
        entities,
        ..Level::default()
    }
    .run();
    let engine = run.world.server.builtins.engine();
    let models = &engine.model_precache;
    assert!(
        models.iter().any(|name| name == "progs/tree.mdl"),
        "{models:?}"
    );
    let edicts = run.world.machine.edicts();
    let left =
        (2..edicts.num_edicts()).filter(|n| edicts.is_free(EdictNumber::new(*n)) == Some(false));
    assert_eq!(left.count(), 0, "a static entity is none of the program's");
    let printed = said(&mut run.world);
    let warning = "Couldn't find spawn function for nobody";
    assert_eq!(printed.matches(warning).count(), 1, "{printed}");
}

// spec FTEBI-49.8: the console names 32 classes that have no function, and no more
#[test]
fn only_the_first_unknown_classes_are_named() {
    let classes: Vec<String> = (0..40)
        .map(|n| format!("{{\n\"classname\" \"nobody{n}\"\n}}\n"))
        .collect();
    let entities = classes.concat();
    let printed = Level {
        entities: &entities,
        ..Level::default()
    }
    .says();
    let warnings = printed.matches("Couldn't find spawn function for");
    assert_eq!(warnings.count(), 32, "{printed}");
}

// spec FTEBI-49.8: a model whose second angle is below 0 turns to any side, and another stays
#[test]
fn a_model_may_turn_to_any_side() {
    /// `svc_spawnstatic`, and where it has the second angle: after the model, the frame, the
    /// colours, the skin, two coordinates and the first angle.
    const STATIC: u8 = 20;
    const YAW: usize = 10;
    let load = |entities: &str| {
        Level {
            entities,
            ..Level::default()
        }
        .run()
        .world
    };
    let yaw = |angle: &str| {
        let world = load(&format!(
            "{{\n\"classname\" \"misc_model\"\n\"model\" \"progs/tree.mdl\"\n\
             \"angles\" \"0 {angle} 0\"\n}}\n"
        ));
        let signon = world.server.messages.signon.bytes();
        let at = signon.iter().position(|byte| *byte == STATIC).unwrap();
        signon[at + YAW]
    };
    // What a level without such a model would have drawn next.
    let mut server = load("").server;
    let drawn = server.builtins.engine_mut().rng.next_rand();
    let side = f64::from(drawn) / 32767.0 * 360.0;
    let mut sent = Message::new(1, Overflow::Fatal).with_protocol(server.messages.protocol);
    sent.write_angle(double_to_float(side));
    assert_ne!(sent.bytes(), [0], "a side that tells a turn from none");
    assert_eq!([yaw("-1")], sent.bytes());
    assert_eq!(yaw("0"), 0);
    assert_eq!(yaw("90"), 64);
}

// spec FTEBI-49.9: the world is written while the level loads, and not after
#[test]
fn the_world_is_closed_once_the_level_has_loaded() {
    let level = Level {
        source: "void() StartFrame = { world.number = world.number + 1; };\n",
        first: "self.number = 5; self.angles = '0 9 0'; self.origin = '0 0 1';",
        ..Level::default()
    };
    let number = |level: &Level<'_>| {
        let mut run = level.run();
        let _stopped = run.frames(2, 0.1);
        let progs = read(&run.progs);
        let slot = usize::try_from(progs.ed_find_field(b"number").unwrap().ofs).unwrap();
        assert_eq!(run.world.vector(0, "angles"), [0.0; 3]);
        let edicts = run.world.machine.edicts();
        let number = edicts.field(EdictNumber::WORLD, slot).unwrap().as_f32();
        (number, said(&mut run.world))
    };
    let warning = "Warning: The world has moved.";
    let (closed, printed) = number(&level);
    assert!((closed - 5.0).abs() < f32::EPSILON, "{closed}");
    assert!(printed.contains(warning), "{printed}");
    let (open, printed) = number(&Level {
        settings: &[("sv_readonlyworld", "0")],
        ..level
    });
    assert!(open > 5.0, "{open}");
    assert!(!printed.contains(warning), "{printed}");
}

// spec FTEBI-49.9: a program learns where players start after the level's first frames
#[test]
fn the_start_spot_comes_after_the_level() {
    let mut run = Level {
        source: "string startspot;\nvoid() StartFrame = { print(\"spot '\", startspot, \"'\\n\"); };\n",
        startspot: Some("gate"),
        ..Level::default()
    }
    .run();
    let bytes = run.progs.clone();
    let progs = read(&bytes);
    run.world.settle(&progs).unwrap();
    let loading = said(&mut run.world);
    assert!(loading.contains("spot ''\n"), "{loading}");
    run.frames(1, 0.1).unwrap();
    let playing = said(&mut run.world);
    assert!(playing.contains("spot 'gate'\n"), "{playing}");
}

// spec FTEBI-49.7: an entity that the map editor adds is spawned as the level's are
#[test]
fn an_entity_added_in_play_is_spawned_as_the_levels_are() {
    let mut run = Level {
        source: "void() spawnfunc_late = { print(\"late \", self.netname, \"\\n\"); };\n",
        ..Level::default()
    }
    .run();
    let bytes = run.progs.clone();
    let progs = read(&bytes);
    let pairs = |class: &str| {
        [("classname", class), ("netname", "late")]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
    };
    let added = run.world.spawn_entity(&progs, &pairs("late")).unwrap();
    let printed = said(&mut run.world);
    assert!(printed.contains("late late\n"), "{printed}");
    let moved = [("origin".to_owned(), "1 2 3".to_owned())];
    run.world.edit_entity(&progs, added, &moved).unwrap();
    let origin = run.world.vector(added, "origin");
    assert_eq!(
        origin.map(f32::to_bits),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
    // An edit of no pairs changes nothing.
    run.world.edit_entity(&progs, added, &[]).unwrap();
    assert!(run.world.in_use(added));
    for refused in [pairs("nobody").as_slice(), &[]] {
        let refused = run.world.spawn_entity(&progs, refused);
        let Err(EditError::Spawn(why)) = refused else {
            panic!("{refused:?}");
        };
        assert!(why.starts_with("no spawn function"), "{why}");
    }
}

// spec FTEBI-49.7: a text means the same in the map as it does when the map editor adds the entity
#[test]
fn an_added_entitys_text_is_read_as_the_maps() {
    const SOURCE: &str =
        "void() spawnfunc_late = { print(\"late '\", self.netname, \"'\\n\"); };\n";
    let late = |printed: &str| {
        let (_, text) = printed.split_once("late '").unwrap();
        text.rsplit_once("'\n").unwrap().0.to_owned()
    };
    for (raw, wanted) in [
        ("Hello\\nWorld", "Hello\nWorld"),
        (r#"a \"b\""#, "a \"b\""),
        (r"c:\\dir", r"c:\dir"),
    ] {
        let entities = format!("{{\n\"classname\" \"late\"\n\"netname\" \"{raw}\"\n}}\n");
        let level = Level {
            source: SOURCE,
            entities: &entities,
            ..Level::default()
        };
        assert_eq!(late(&level.says()), wanted);
    }
    for (raw, wanted) in [
        ("Hello\\nWorld", "Hello\nWorld"),
        (r#"a \"b\""#, "a \"b\""),
        (r"c:\\dir", r"c:\dir"),
        // A map cannot have these two.
        (r#"a "b""#, "a \"b\""),
        (r"end\", r"end\"),
    ] {
        let mut run = Level {
            source: SOURCE,
            ..Level::default()
        }
        .run();
        let bytes = run.progs.clone();
        let pairs = [("classname", "late"), ("netname", raw)];
        let pairs = pairs.map(|(key, value)| (key.to_owned(), value.to_owned()));
        run.world.spawn_entity(&read(&bytes), &pairs).unwrap();
        assert_eq!(late(&said(&mut run.world)), wanted, "{raw}");
    }
}

// spec BRIDGE-4.18: the editor finds an entity of the map whose class the program gave it, and not
// one that left the level
#[test]
fn the_editor_finds_the_entities_that_are_in_the_level() {
    let run = Level {
        source: "void() SV_OnEntityPreSpawnFunction = {\n\
                 if (self.classname == \"\") self.classname = \"thing\"; };\n\
                 void() brief = { remove(self); };\n",
        entities: "{\n\"number\" \"1\"\n}\n{\n\"classname\" \"brief\"\n}\n",
        ..Level::default()
    }
    .run();
    let is_found = |place| run.world.map_edict(MapPlace::new(place)).is_some();
    assert_eq!([0, 1, 2].map(is_found), [true, true, false]);
}

// spec FTEBI-49.7: an entity that removes itself, or that the settings leave out, was still spawned
// as the level's are
#[test]
fn an_added_entity_may_leave_at_once() {
    let mut run = Level {
        source: "void() brief = { print(\"brief\\n\"); remove(self); };\n",
        first: "precache_model(\"progs/tree.mdl\");",
        settings: &[("skill", "1")],
        ..Level::default()
    }
    .run();
    let bytes = run.progs.clone();
    let progs = read(&bytes);
    let mut add = |pairs: &[(&str, &str)]| {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        let added = run.world.spawn_entity(&progs, &pairs);
        let signon = run.world.server.messages.signon.bytes().len();
        let counted = run.world.server.builtins.engine().buffers.signon;
        (added, signon, counted)
    };
    let (brief, signon, counted) = add(&[("classname", "brief")]);
    assert!(brief.is_ok(), "{brief:?}");
    let not_medium = "512";
    let left_out = add(&[("classname", "thing"), ("spawnflags", not_medium)]);
    assert!(left_out.0.is_ok(), "{left_out:?}");

    // A static entity of a model that the clients do not have is refused, and they hear nothing.
    let strange = add(&[("classname", "misc_model"), ("model", "progs/strange.mdl")]);
    let named = EditError::NotPrecached("progs/strange.mdl".to_owned());
    assert_eq!(strange, (Err(named), signon, counted));
    let (known, after, _) = add(&[("classname", "misc_model"), ("model", "progs/tree.mdl")]);
    assert!(known.is_ok(), "{known:?}");
    assert!(after > signon, "the clients are told of the static entity");
}

// spec FTEBI-49.6: Hexen II leaves entities out by the class of the player too
#[test]
fn hexen2_leaves_entities_out_by_the_player() {
    let entities = [
        (1, 0x100),
        (2, 0x400),
        (3, 0x2000),
        (4, 0x8000),
        (5, 0x10000),
        (6, 0x20000),
    ]
    .map(|(number, flags)| {
        format!(
            "{{\n\"classname\" \"thing\"\n\"health\" \"{number}\"\n\"spawnflags\" \"{flags}\"\n}}\n"
        )
    })
    .concat();
    let stay = |settings: &[(&str, &str)]| {
        let level = Level {
            settings,
            ..Level::default()
        };
        let source = "void(string a, string b, string c) say = #339;\n\
            string(float n) ftos = #26;\n\
            void() worldspawn = {};\n\
            void() thing = { say(\"thing \", ftos(self.health), \"\\n\"); };\n";
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            ..level.options()
        };
        let mut run = hexen2_with(&hexen2_ledge(), source, &entities, Vec::new(), options);
        let printed = said(&mut run.world);
        printed
            .lines()
            .filter_map(|line| line.strip_prefix("thing "))
            .collect::<String>()
    };
    let paladin = stay(&[("cl_playerclass", "1"), ("skill", "1")]);
    let necromancer = stay(&[("cl_playerclass", "3"), ("skill", "1")]);
    // uHexen2's name is the same setting.
    assert_eq!(
        stay(&[("_cl_playerclass", "3"), ("skill", "1")]),
        necromancer
    );
    let demoness = stay(&[("cl_playerclass", "5"), ("skill", "1")]);
    // Each number is the flag that would have left it out: 1 and 2 a class, 3 the skill, and 4 to
    // 6 deathmatch, coop and playing alone.
    assert_eq!((paladin.as_str(), necromancer.as_str()), ("245", "145"));
    assert_eq!(demoness, necromancer);
    assert_eq!(stay(&[("coop", "1"), ("skill", "1")]), "1246");
    let both = [("coop", "1"), ("deathmatch", "1"), ("skill", "1")];
    assert_eq!(stay(&both), "1256");
}
