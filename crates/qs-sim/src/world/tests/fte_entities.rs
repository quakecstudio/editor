// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTE's builtins do with entities, functions, extensions and settings, where the programs of
//! `docs/spec/vectors/fte-server/` cannot show it.

use std::rc::Rc;

use qc_builtins::system::{Host, MemorySystem, System};
use qc_edict::EdictNumber;
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::hexen2::{hexen2_ledge, hexen2_with};
use super::host::on_fteqw;
use super::{Running, compile_for_fteqw, entity, ledge, quake_on, running_from};
use crate::protocol::EntAlpha;
use crate::world::quakeworld::tests::{checked_models, quake_world_progs_with, settled_with};
use crate::{LoadOptions, MaxPlayers, WorldError};

/// What the programs call.
const CALLS: &str = "entity(entity e) nextent = #0;\n\
    entity(entity from, optional entity to) copyentity = #0;\n\
    entity(float number, optional __out float was) respawnedict = #0;\n\
    float(entity e, float how) entityprotection = #0;\n\
    float(entity e, string s, optional float offset) parseentitydata = #0;\n\
    void(entity e) eprint = #0;\nvoid() coredump = #0;\n\
    float(string name, float mode, ...) fopen = #0;\nvoid(float file) fclose = #0;\n\
    void(float file, entity e) writetofile = #0;\nvoid(string s, ...) print = #0;\n\
    string(float n) ftos = #0;\nstring(string s, ...) strcat = #0;\n\
    void(string s, ...) localcmd = #0;\nvoid(string name, string value) cvar_set = #0;\n\
    void(string name, float type, void *at) setwatchpoint = #0;\n\
    float(float clock) gettime = #0;\nvoid(...) callfunction = #0;\n\
    __variant(float program, string name, ...) externcall = #0;\n\
    float(string name, optional entity client) checkextension = #0;\n\
    entity(entity start, .float field, ...) findfloat = #0;\n\
    entity(entity start, .float field, float match) findflags = #0;\n\
    .float t_float, drawflags, Version, dimension_see; .string t_name; .vector t_vector;\n";

/// What runs `call` once the map has loaded.
const TICKER: &str = "void() ticker = { self.think = call; self.nextthink = time + 0.15; };\n";

/// The level after a few frames of `source`, whose `call` runs once the map has loaded.
fn played(source: &str, options: LoadOptions) -> Result<Running, WorldError> {
    let mut run = on_fteqw(&format!("{CALLS}{source}{TICKER}"), "", options);
    run.frames(4, 0.1)?;
    Ok(run)
}

/// The options of a level with the files `files`.
fn with_files(files: &Rc<MemorySystem>) -> LoadOptions {
    let system: Rc<dyn System> = Rc::<MemorySystem>::clone(files);
    LoadOptions {
        system: Some(Host::Given(system)),
        program_file: "mine.dat".to_owned(),
        ..LoadOptions::default()
    }
}

fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

/// What `calls` print, or the error that they end the server with.
fn printed(calls: &str) -> String {
    let source = format!("void() call = {{ {calls} }};\n");
    match played(&source, LoadOptions::default()) {
        Ok(run) => console(&run),
        Err(error) => error.to_string(),
    }
}

// spec FTEBI-15.1: without a free number the server ends
// spec FTEBI-15.7: so does a number past the most
#[test]
fn a_program_that_makes_too_many_entities_ends_the_server() {
    let full = printed("while (1) spawn();");
    assert!(
        full.contains("ED_Alloc: no free edicts (max is 32000)"),
        "{full}"
    );
    let past = printed("respawnedict(32000);");
    assert!(
        past.contains("ED_AllocIndex: index 32000 exceeds limit of 32000"),
        "{past}"
    );
    let last = printed("respawnedict(31999); print(\"made\");");
    assert!(last.contains("made"), "{last}");
}

// spec FTEVM-18.9: only the run that a builtin started stops
// spec FTEVM-21.2: what the stopped functions covered is as it was
// spec FTEBI-31.1: an entity with an error is printed and freed, and the server goes on
#[test]
fn an_error_of_an_entity_stops_its_functions() {
    let source = "void() fails = { local float n = 3; objerror(\"is bad\"); print(\"never\"); };\n\
        void() stops = { local float n = 4; fails(); print(\"never\"); };\n\
        void() call = { local float n = 7; local entity me = self; self = spawn(); \
        self.t_name = \"bad one\"; local entity bad = self; callfunction(\"stops\"); self = me; \
        if (n == 7) print(\"goes on \", ftos(wasfreed(bad)), \"\\n\"); };\n";
    let source = format!("void(string s) objerror = #0;\nfloat(entity e) wasfreed = #0;\n{source}");
    let text = console(&played(&source, LoadOptions::default()).unwrap());
    let (before, after) = text.split_once("Program error: is bad\n").unwrap();
    assert!(before.contains("bad one\n"), "{text}");
    assert!(after.contains("goes on 1\n"), "{text}");
    assert!(!text.contains("never"), "{text}");
}

// spec FTEBI-31.2: an entity's fields, but those that are 0 and the parts of a vector
#[test]
fn an_entity_in_error_is_printed() {
    let printed = |calls: &str| {
        let source = format!(
            "void(string s) objerror = #0;\nvoid() fails = {{ objerror(\"is bad\"); }};\n\
             void() call = {{ local entity me = self; self = spawn(); {calls} \
             callfunction(\"fails\"); self = me; }};\n"
        );
        let text = console(&played(&source, LoadOptions::default()).unwrap());
        let (before, _) = text.split_once("Program error: is bad\n").unwrap();
        before.to_owned()
    };
    let text = printed("self.t_name = \"bad one\"; self.avelocity = '0 2 0';");
    let (_, fields) = text.split_once("\nEDICT ").unwrap();
    let fields: Vec<&str> = fields.lines().skip(1).collect();
    let line = |name: &str| {
        let mut named = fields.iter().filter(|line| line.starts_with(name));
        named
            .next()
            .map(|line| line.trim_start_matches(name).trim())
    };
    assert_eq!(line("t_name"), Some("bad one"));
    assert_eq!(line("avelocity"), Some("'0 2 0'"));
    assert_eq!(line("avelocity_y"), None);
    assert_eq!(line("velocity"), None);
    let text = printed("remove(self);");
    assert!(text.ends_with("FREE\n"), "{text}");
    assert!(!text.contains("EDICT"), "{text}");
}

// spec FTEBI-15.2: what a new entity starts with, and how often its number was used
#[test]
fn a_new_entity_has_ftes_values() {
    let text = printed(
        "local entity e = respawnedict(100); eprint(e); remove(e); e = respawnedict(100); eprint(e);",
    );
    let first = "Entity 100:\n{\n\"dimension_solid\" \"255\"\n\"dimension_hit\" \"255\"\n\
        \"drawflags\" \"96\"\n\"dimension_see\" \"255\"\n\"dimension_seen\" \"255\"\n\
        \"Version\" \"1\"\n\"uniquespawnid\" \"1\"\n}\n\n";
    assert!(text.contains(first), "{text}");
    assert!(text.contains(&first.replace("\"1\"", "\"2\"")), "{text}");
}

// spec FTEBI-15.2: the program's own value for the dimensions, and an entity of the map has it too
#[test]
fn a_program_says_which_dimension_an_entity_is_in() {
    let source = "float dimension_default = 7;\n\
        void() call = { print(ftos(self.dimension_see), ftos(spawn().dimension_see)); };\n";
    let run = played(source, LoadOptions::default()).unwrap();
    assert!(console(&run).contains("77"), "{}", console(&run));
}

// spec FTEBI-15.8: what is protected is not written
// spec FTEVM-10.4: neither by a statement nor by a builtin
// spec FTEBI-15.9: the world and players are not freed
// spec FTEBI-15.10: an entity that is free or protected is not copied to
#[test]
fn a_protected_entity_is_not_written() {
    for (calls, message) in [
        (
            "local entity e = spawn(); entityprotection(e, 1); e.t_float = 1;",
            "assignment to read-only entity",
        ),
        (
            "local entity e = spawn(); entityprotection(e, 1); copyentity(self, e);",
            "PF_copyentity: destination is read-only",
        ),
        (
            "local entity e = spawn(); remove(e); copyentity(self, e);",
            "PF_copyentity: destination is free",
        ),
        (
            "local entity e = spawn(); remove(e); copyentity(e, self);",
            "PF_copyentity: source is free",
        ),
        (
            "local entity e = spawn(); remove(e); entityprotection(e, 1);",
            "PF_entityprotection: entity is free",
        ),
        ("remove(nextent(world));", "cannot free player entities"),
        ("makestatic(nextent(world));", "cannot free player entities"),
        (
            "cvar_set(\"developer\", \"1\"); makestatic(world);",
            "cannot free world entity",
        ),
        // The map has started, so the world is protected.
        ("setorigin(world, '1 2 3');", "setorigin on entity 0\n"),
        (
            "setsize(world, '0 0 0', '1 1 1');",
            "setsize on readonly entity 0\n",
        ),
        ("setmodel(world, \"\");", "setmodel edict 0 is read-only\n"),
        (
            "entityprotection(world, 0); world.t_float = 1; eprint(world);",
            "\"t_float\" \"1\"",
        ),
    ] {
        let text = printed(calls);
        assert!(text.contains(message), "{calls}: {text}");
    }
}

// spec FTEBI-16.5: an entity goes to an open file as text
// spec FTEBI-16.6: a text that ends too early sets what there is
// spec FTEBI-16.8: a core has the functions, the globals and the entities
#[test]
fn a_program_writes_what_it_holds_to_files() {
    let files = Rc::new(MemorySystem::new(b"mod", &[]));
    let source = "void() call = { local entity e = respawnedict(50); e.t_name = \"kept\"; \
        e.t_vector = '1 2 3'; local float f = 2.5; \
        self.frags = parseentitydata(e, \"{ \\\"t_float\\\" \\\"4\\\" \"); \
        local float file = fopen(\"ent.txt\", 2); writetofile(file, e); fclose(file); \
        coredump(); };\n";
    let run = played(source, with_files(&files)).unwrap();
    assert_eq!(run.world.float(2, "frags"), 0.0);
    let read = |name: &[u8]| String::from_utf8(files.read(name).unwrap()).unwrap();
    let written = read(b"data/ent.txt");
    for line in [
        "\"t_name\" \"kept\"\n",
        "\"t_float\" \"4\"\n",
        "\"t_vector\" \"1 2 3\"\n",
    ] {
        assert!(written.contains(line), "{written}");
    }
    let core = read(b"core.txt");
    for part in [
        "\"filename\" \"mine.dat\"\n",
        "general {\n\"maxprogs\" \"64\"\n",
        "stacktrace {\n//0 mine.dat\n\t\"0:call\" //",
        "\t\t\"e\" \"entity 50\"\n",
        "\t\t\"f\"\t\"2.5\"\n",
        "globals 0 {\n",
        "\"time\" \"",
        "entity 50{\n",
        "\"t_name\" \"kept\"\n",
    ] {
        assert!(core.contains(part), "{part}\n{core}");
    }
    assert!(!core.contains("entity 49{"), "a free entity is not in it");
}

// spec FTEBI-14.5: `localcmd` joins its texts for the console, whose buffer is FTE's
#[test]
fn a_program_runs_commands_under_fteqw() {
    let commands = |calls: &str| {
        // The console has not run them yet.
        let source = format!(
            "void(string s, ...) localcmd = #0;\nstring(string s, ...) strcat = #0;\n\
             void() call = {{ {calls} }};\n\
             void() ticker = {{ self.think = call; self.nextthink = time + 0.05; }};\n"
        );
        let run = on_fteqw(&source, "", LoadOptions::default());
        run.world.server.builtins.engine().command_buffer.clone()
    };
    assert_eq!(commands("localcmd(\"echo \", \"a\\n\");"), b"echo a\n");
    let frame_rate = "localcmd(\"host_framerate 0\\n\");";
    assert_eq!(commands(frame_rate), b"sv_mintic 0\n");
    let doubled = "local string s = \"0123456789abcdef\"; local float i; \
        for (i = 0; i < 11; i++) s = strcat(s, s); localcmd(s); localcmd(s);";
    assert_eq!(commands(doubled).len(), 32768, "65536 bytes do not fit");
}

// spec FTEVM-22.2: a change that the engine made is said when the next function runs, and a string
// with the text that it is now
#[test]
fn a_watched_word_is_told_of() {
    let text = console(
        &played(
            "void() thinks = {};\nstring name;\n\
             void() call = { setwatchpoint(\"name\", 1, &name); name = \"new\"; \
             setwatchpoint(\"next\", 2, &self->nextthink); \
             self.think = thinks; self.nextthink = 0.05; };\n",
            LoadOptions::default(),
        )
        .unwrap(),
    );
    for line in [
        "Watch point hit in call, \"name\" changed, now set to new.\n",
        "Watch point hit in call, \"next\" changed from ",
        "Watch point \"next\" changed by engine from 0.05 to 0.\n",
    ] {
        assert!(text.contains(line), "{line}{text}");
    }
}

// spec FTEBI-19.4: a function there is none of, and no `MissingFunc`
#[test]
fn a_missing_function_ends_the_server() {
    let error = printed("externcall(0, \"nothing\");");
    assert!(error.contains("Couldn't find function nothing"), "{error}");
}

// spec FTEBI-36.2: an extension that a client must know is not there for a bot
#[test]
fn a_bot_knows_no_extension() {
    let source = format!(
        "{CALLS}void() PutClientInServer = {{}};\n\
         void(entity client) asked = {{ print(ftos(checkextension(\"DP_ENT_ALPHA\", client))); }};\n\
         void() call = {{ print(\"asked \", ftos(checkextension(\"DP_ENT_ALPHA\"))); \
         asked(world); asked(nextent(world)); asked(nextent(nextent(world))); \
         asked(self); }};\n\
         void() ticker = {{ self.think = call; self.nextthink = time + 1; }};\n"
    );
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let program = compile_for_fteqw(&source);
    let ticker = entity("ticker", "0 0 0", "");
    let mut run = running_from(&ledge(), program, &ticker, Vec::new(), options);
    run.connect();
    let progs = Progs::read(&run.progs).unwrap();
    run.world.console("addbot\n");
    run.world.execute_console(&progs);
    assert_eq!(run.world.host_bots().len(), 1);
    run.frames(12, 0.1).unwrap();
    assert!(console(&run).contains("asked 11101"), "{}", console(&run));
}

// spec FTEBI-51.1, FTEBI-51.2: a global of a setting makes it, and takes its value
// spec FTEBI-51.3: it follows the setting from the next statement on
#[test]
fn a_global_holds_a_setting() {
    let source = "var float autocvar_t_speed = 5; var string autocvar_t_name = \"none\";\n\
        vector autocvar_t_way = '1 2 3'; float autocvar_t_set = 1; float autocvar_password = 3;\n\
        float autocvar_pr_maxedicts; float autocvar_max_edicts; float autocvar_t_part_x = 4;\n\
        int autocvar_t_count = 7i; float autocvar_ = 6;\n\
        void() say = { print(\"+\", ftos(autocvar_t_speed), \" \", autocvar_t_name, \" \", \
        ftos(autocvar_t_way_y), \" \", ftos(autocvar_t_set)); print(\"\\n\"); };\n\
        void() call = { say(); cvar_set(\"t_speed\", \"12\"); cvar_set(\"t_name\", \"new\"); \
        cvar_set(\"t_way\", \"4 5\"); say(); cvar_set(\"t_name\", \"\"); \
        if (*(int *)&autocvar_t_name == 0i) print(\"null\\n\"); \
        cvar_set(\"t_count\", \"9\"); if (autocvar_t_count == 9i) print(\"nine\\n\"); cvar_set(\"max_edicts\", \"2000\"); \
        if (autocvar_pr_maxedicts == 2000 && autocvar_max_edicts == 2000) print(\"both\\n\"); };\n";
    let options = LoadOptions {
        startup: b"set t_set 8\n".to_vec(),
        ..LoadOptions::default()
    };
    let run = played(source, options).unwrap();
    let text = console(&run);
    for said in [
        "+5 none 2 8\n",
        "+12 new 5 8\n",
        "null\n",
        "nine\n",
        "both\n",
    ] {
        assert!(text.contains(said), "{said}{text}");
    }
    let cvars = &run.world.server.builtins.engine().cvars;
    assert_eq!(cvars.text("t_way"), Some("4 5"));
    assert_eq!(cvars.text("t_part_x"), None, "a part of a vector");
    assert_eq!(cvars.text(""), None, "a setting has a name");
}

// spec FTEBI-51.3: a setting that the console changes is in the global when the next function runs
#[test]
fn a_global_follows_the_console() {
    let source = "float autocvar_t_speed = 5;\n\
        void() call = { print(\"+\", ftos(autocvar_t_speed), \"\\n\"); self.nextthink = time + 0.1; };\n";
    let mut run = played(source, LoadOptions::default()).unwrap();
    assert!(console(&run).ends_with("+5\n"), "{}", console(&run));
    run.world.console("t_speed 9\n");
    run.frames(2, 0.1).unwrap();
    assert!(console(&run).ends_with("+9\n"), "{}", console(&run));
}

// spec FTEBI-51.4: a text in a global is as the player's language has it, in the first file there
// is, and the texts for every program count last
#[test]
fn a_text_is_translated() {
    let own = b"msgid \"Hello\"\nmsgstr \"Hallo\"\nmsgid \"Bye\"\nmsgstr \"\"\n";
    let common = b"msgid \"Yes\"\nmsgstr \"Ja\"\n";
    let files = Rc::new(MemorySystem::new(
        b"mod",
        &[("mine.dat.de.po", own), ("common.default.po", common)],
    ));
    let source = "string dotranslate_hello = \"Hello\"; string dotranslate_bye = \"Bye\";\n\
        string dotranslate_yes = \"Yes\"; string hello = \"Hello\";\n\
        void() call = { print(dotranslate_hello, \" \", dotranslate_bye, \" \", \
        dotranslate_yes, \" \", hello); };\n";
    let options = LoadOptions {
        settings: vec![("lang".to_owned(), "de-AT".to_owned())],
        ..with_files(&files)
    };
    let run = played(source, options).unwrap();
    let text = console(&run);
    assert!(text.contains("Hallo Bye Ja Hello"), "{text}");
}

// spec FTEBI-51.1: a setting that a global makes has the global's value, a whole number too
#[test]
fn a_whole_number_makes_a_setting() {
    let source = "int autocvar_t_count = 7i;\nvoid() call = {};\n";
    let run = played(source, LoadOptions::default()).unwrap();
    let cvars = &run.world.server.builtins.engine().cvars;
    assert_eq!(cvars.text("t_count"), Some("7"));
}

// spec FTEBI-14.2: a clock that is not the computer's goes on by the time of each frame
#[test]
fn the_servers_clock_goes_on_with_its_frames() {
    let source = "float first;\nvoid() later = { self.frags = gettime(0) - first; };\n\
        void() call = { first = gettime(0); self.think = later; self.nextthink = time + 0.25; };\n";
    let mut run = played(source, LoadOptions::default()).unwrap();
    run.frames(3, 0.1).unwrap();
    let passed = run.world.float(2, "frags");
    assert!((0.15..0.35).contains(&passed), "{passed}");
}

// spec FTEBI-14.3: a builtin that is called by its name has the parameters before the name
#[test]
fn a_builtin_is_called_by_its_name() {
    let text = printed("callfunction(\"one\", \"two\", \"print\"); print(\".\");");
    assert!(text.contains("onetwo."), "{text}");
}

// spec FTEBI-15.9: an entity that is removed is out of the map, also when its number is used again
#[test]
fn a_removed_entity_is_out_of_the_map() {
    let source = "float(entity e) num_for_edict = #0;\n\
        float() stopped = { traceline('0 0 100', '0 0 200', 0, self); return trace_fraction; };\n\
        void(entity e) box = { e.solid = 2; e.absmin = '-10 -10 140'; e.absmax = '10 10 160'; \
        e.mins = '-10 -10 -10'; e.maxs = '10 10 10'; e.size = '20 20 20'; \
        e.origin = '0 0 150'; };\n\
        void() call = { local entity e = spawn(); box(e); setorigin(e, '0 0 150'); \
        self.frags = stopped(); local float number = num_for_edict(e); remove(e); \
        box(respawnedict(number)); self.health = stopped(); };\n";
    let run = played(source, LoadOptions::default()).unwrap();
    let in_the_map = run.world.float(2, "frags");
    assert!(in_the_map < 1.0, "{in_the_map}");
    assert_eq!(run.world.float(2, "health"), 1.0);
}

// spec FTEBI-15.2: a player's entity starts as any other, before the program puts the player in
#[test]
fn a_players_entity_has_ftes_values() {
    let source = "\
        .float drawflags, Version, uniquespawnid, dimension_see, dimension_hit;\n\
        void() ticker = {};\n\
        void() PutClientInServer = { self.frags = self.dimension_see + self.dimension_hit; \
        self.health = self.drawflags; self.ammo_nails = self.Version + self.uniquespawnid; };\n";
    let mut run = on_fteqw(source, "", LoadOptions::default());
    run.connect();
    let value = |name| run.world.float(super::P, name);
    assert_eq!(
        ["frags", "health", "ammo_nails", "colormap"].map(value),
        [510.0, 96.0, 2.0, 1.0]
    );
}

// spec NET-6.8: an entity that FTE's `remove` or `makestatic` frees leaves no alpha to the next one
#[test]
fn a_freed_entity_leaves_no_alpha() {
    for free in ["remove", "makestatic"] {
        let source = format!(
            "entity kept;\nvoid() gone = {{ {free}(kept); self.nextthink = 0; }};\n\
             void() call = {{ kept = respawnedict(60); self.think = gone; \
             self.nextthink = time + 0.8; }};\n"
        );
        let mut run = played(&source, LoadOptions::default()).unwrap();
        let half = EntAlpha::encode(0.5);
        run.world.server.messages.set_alpha(60, half);
        run.frames(10, 0.1).unwrap();
        assert_eq!(
            run.world.server.messages.alpha(60),
            EntAlpha::DEFAULT,
            "{free}"
        );
    }
}

// spec FTEBI-15.9: QuakeWorld's server clears an entity's `classname`, and with `pr_imitatemvdsv`
// its `health` and `impulse`
#[test]
fn quake_worlds_server_clears_more_of_an_entity() {
    let source = "entity() spawn = #14;\nvoid(entity e) remove = #15;\nentity kept;\n";
    let spawned = "kept = spawn(); kept.classname = \"x\"; kept.health = 5; kept.impulse = 6; \
        kept.frags = 7; remove(kept);";
    let bytes = quake_world_progs_with(spawned, source);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    for (imitates, left) in [("0", [5.0, 6.0]), ("1", [0.0, 0.0])] {
        let options = LoadOptions {
            profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
            settings: vec![("pr_imitatemvdsv".to_owned(), imitates.to_owned())],
            ..LoadOptions::default()
        };
        let world = settled_with(&progs, 1, checked_models(), options);
        let edicts = world.machine.edicts();
        let freed = (0..edicts.num_edicts())
            .find(|n| world.float(*n, "frags") > 6.0)
            .unwrap();
        assert_eq!(edicts.is_free(EdictNumber::new(freed)), Some(true));
        assert_eq!(
            ["health", "impulse"].map(|name| world.float(freed, name)),
            left
        );
        assert_eq!(world.float(freed, "classname").to_bits(), 0);
    }
}

// spec FTEBI-15.8: in Hexen II only a developer hears that `setsize` had a free entity
// spec FTEBI-15.9: Hexen II's `makestatic` frees an entity as `remove` does
#[test]
fn hexen2s_free_entity_is_quietly_passed_over() {
    let source = "void(entity e) remove = #15;\nvoid(entity e) makestatic = #69;\n\
        .float pvsflags;\n\
        void() ticker = { local entity e = spawn(); e.pvsflags = 3; e.frags = 7; \
        makestatic(e); setsize(e, '0 0 0', '1 1 1'); \
        e.health = 1 + e.pvsflags; };\n";
    for (developer, is_said) in [("0", false), ("1", true)] {
        let options = LoadOptions {
            profile: GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap(),
            settings: vec![("developer".to_owned(), developer.to_owned())],
            ..LoadOptions::default()
        };
        let entities = entity("ticker", "0 0 0", "");
        let run = hexen2_with(&hexen2_ledge(), source, &entities, Vec::new(), options);
        assert_eq!(
            console(&run).contains(" was free\n"),
            is_said,
            "{}",
            console(&run)
        );
        let count = run.world.machine.edicts().num_edicts();
        let freed = (0..count)
            .find(|n| run.world.float(*n, "frags") > 6.0)
            .unwrap();
        assert_eq!(run.world.vector(freed, "maxs"), [0.0; 3]);
        let edicts = run.world.machine.edicts();
        assert_eq!(edicts.is_free(EdictNumber::new(freed)), Some(true));
        assert_eq!(run.world.float(freed, "health"), 1.0);
    }
}

// spec FTEBI-15.9: an entity of the map that the program has no function for is freed
#[test]
fn an_entity_of_the_map_without_a_function_is_freed() {
    let source = "void() ticker = {};\nvoid() worldspawn = {};\n";
    let entities = [
        entity("ticker", "0 0 0", ""),
        entity("nothing_known", "0 0 0", ""),
    ];
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let program = compile_for_fteqw(source);
    let run = running_from(&ledge(), program, &entities.concat(), Vec::new(), options);
    let edicts = run.world.machine.edicts();
    let is_free = |number| edicts.is_free(EdictNumber::new(number)).unwrap();
    assert_eq!([0, 2, 3].map(is_free), [false, false, true]);
}

// spec FTEBI-15.3: `findfloat` without a value, and a field that no entity has, are errors
#[test]
fn a_search_that_is_wrong_ends_the_server() {
    let text = printed("findfloat(world, t_float);");
    assert!(text.contains("PF_FindFloat (#98): callargc != 3"), "{text}");
    let source = "void() call = { local .float past; *(int *)&past = PAST; \
        if (!findflags(world, past, 4096)) print(\"none\"); };\n";
    let with = |past: usize| {
        let source = source.replace("PAST", &format!("{past}i"));
        played(&source, LoadOptions::default())
    };
    let run = with(0).unwrap();
    let fields = run.world.machine.edicts().layout().entityfields();
    let last = with(fields - 1).unwrap();
    assert!(console(&last).contains("none"), "{}", console(&last));
    let error = with(fields).err().unwrap().to_string();
    assert!(error.contains("PF_FindFlags: bad field"), "{error}");
}

// spec FTEBI-14.5: a developer of level 2 sees each command
#[test]
fn a_developer_sees_the_commands_of_a_program() {
    for (developer, is_said) in [("1", false), ("2", true)] {
        let calls = format!("cvar_set(\"developer\", \"{developer}\"); localcmd(\"echo a\\n\");");
        let text = printed(&calls);
        assert_eq!(
            text.contains("localcmd: echo a\n"),
            is_said,
            "{developer}: {text}"
        );
    }
}

// spec FTEBI-16.5, FTEBI-2.6: the console shows the start of a long entity
#[test]
fn a_long_entity_is_printed_in_part() {
    let text = printed(
        "local entity e = respawnedict(100); local float i; e.t_name = \"abcdefgh\"; \
         for (i = 0; i < 10; i++) e.t_name = strcat(e.t_name, e.t_name); \
         print(\"<\"); eprint(e); print(\">\");",
    );
    let (_, text) = text.split_once('<').unwrap();
    let (entity, _) = text.split_once('>').unwrap();
    assert!(entity.starts_with("Entity 100:\n{\n"), "{entity}");
    assert_eq!(entity.len(), 4094);
}

// spec FTEBI-16.8: the values of a function's locals, and the globals that a saved game keeps
#[test]
fn a_core_shows_each_kind_of_value() {
    let files = Rc::new(MemorySystem::new(b"mod", &[]));
    let source = "void() thinks = {}; var void() t_held = thinks; var void() t_wrong = thinks;\n\
        var float t_kept = 2; var vector t_way = '1 2 3'; var float *t_at; nosave float t_lost = 4;\n\
        void() call = { local void() none, one = thinks, bad; local float *at; \
        local .float ref = t_float; local vector way = '1 2.5 3'; local int count = 3i; \
        *(int *)&bad = 0x02000005i; *(int *)&t_wrong = 0x01000002i; t_at = &t_kept; \
        coredump(); };\n";
    played(source, with_files(&files)).unwrap();
    let core = String::from_utf8(files.read(b"core.txt").unwrap()).unwrap();
    let (_, core) = core.split_once("stacktrace {").unwrap();
    let (stack, rest) = core.split_once("globals 0 {").unwrap();
    for line in [
        "\t\t\"none\"\t\"NULL function\"\n",
        "\t\t\"one\"\t\"0:thinks()\"\n",
        "\t\t\"bad\"\t\"Bad function 2:5\"\n",
        "\t\t\"at\"\t\"0\"\n",
        "\t\t\"ref\"\t\".t_float (#",
        "\t\t\"way\"\t\"'1 2.5 3'\"\n",
        "\t\t\"count\"\t\"3\"\n",
    ] {
        assert!(stack.contains(line), "{line}{stack}");
    }
    for line in [
        "\"t_held\" \"0:thinks\"\n",
        "\"t_wrong\" \"BAD FUNCTION INDEX: 0x1000002\"\n",
        "\"t_kept\" \"2\"\n",
        "\"t_way\" \"1 2 3\"\n",
    ] {
        assert!(rest.contains(line), "{line}{rest}");
    }
    for name in [
        "\"thinks\"",
        "\"call\"",
        "\"t_way_x\"",
        "\"t_at\"",
        "\"t_lost\"",
    ] {
        assert!(!rest.contains(name), "{name}{rest}");
    }
}

// spec FTEBI-16.8: a core has each local of a function and nothing after the last
#[test]
fn a_core_ends_a_function_with_its_last_local() {
    let files = Rc::new(MemorySystem::new(b"mod", &[]));
    let source = "void(float t_first, entity t_last) inner = { coredump(); };\n\
        void() call = { inner(3, world); };\n";
    played(source, with_files(&files)).unwrap();
    let core = String::from_utf8(files.read(b"core.txt").unwrap()).unwrap();
    let inner = "\t{\n\t\t\"t_first\"\t\"3\"\n\t\t\"t_last\" \"entity 0\"\n\t}\n";
    assert!(core.contains(inner), "{core}");
}

// spec FTEBI-16.8: a core has every entity, however many there are
#[test]
fn a_core_has_every_entity() {
    let files = Rc::new(MemorySystem::new(b"mod", &[]));
    let source = "void() call = { local float i; \
        for (i = 100; i <= 20000; i++) respawnedict(i); coredump(); };\n";
    played(source, with_files(&files)).unwrap();
    let core = files.read(b"core.txt").unwrap();
    assert!(core.len() > 1024 * 1024 + 8, "{}", core.len());
    let core = String::from_utf8(core).unwrap();
    assert!(core.contains("\nentity 20000{\n"));
    assert!(core.ends_with("\n}\n"));
}
