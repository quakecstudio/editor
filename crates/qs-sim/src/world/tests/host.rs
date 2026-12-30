// SPDX-License-Identifier: GPL-3.0-or-later

//! The host's part of a frame: the random source, the frame time's double arithmetic and the
//! client's string commands.

use std::rc::Rc;

use qc_builtins::engine_state::Rng;
use qc_builtins::fte::system::{Host, MemorySystem, System};
use qc_builtins::math::random;
use qc_progs::OpcodeSet;
use qc_vm::convert::float_to_int;

use super::{P, Running, compile_for_fteqw, entity, ledge, player, run_on, running_from};
use crate::{EngineProfile, LoadOptions, UserCmd, WorldError};

/// The frame `Host_FilterTime` runs at most often, 1/72 of a second.
const FRAME: f64 = 1.0 / 72.0;

/// Whether the client's messages since the last call hold `text`.
fn printed(run: &mut Running, text: &[u8]) -> bool {
    run.world
        .take_messages(crate::ClientId::FIRST)
        .packets
        .iter()
        .any(|packet| packet.windows(text.len()).any(|w| w == text))
}

/// `source`'s ticker, built for FTEQW and run with its opcodes for a frame.
fn on_ftes_opcodes(source: &str) -> Running {
    on_fteqw(source, LoadOptions::default())
}

/// [`on_ftes_opcodes`] with the rest of `options`.
pub(super) fn on_fteqw(source: &str, options: LoadOptions) -> Running {
    let options = LoadOptions {
        opcodes: OpcodeSet::Fteqw,
        ..options
    };
    let entities = entity("ticker", "0 0 0", "");
    let mut run = running_from(
        &ledge(),
        compile_for_fteqw(source),
        &entities,
        Vec::new(),
        options,
    );
    run.frames(1, 0.1).unwrap();
    run
}

// spec FTEVM-17.2, FTEVM-18.7: a warning is a line of the server's console, and the program carries on
#[test]
fn a_warning_is_on_the_console() {
    let run = on_ftes_opcodes(
        "int bits;\n\
         void() ticker = { bits = -2147418113i; string *at = (string *)&bits; \
         if (*at != \"x\") self.frags = 1; };\n",
    );
    assert_eq!(run.world.float(2, "frags"), 1.0);
    let console = String::from_utf8_lossy(&run.world.server.console_out);
    assert!(
        console.contains("invalid temp string 8000ffff\n"),
        "{console}"
    );
    assert_eq!(console.matches("ticker").count(), 0, "no call stack");
}

// spec FTEVM-11.3, FTEVM-12.4: a pointer into a builtin's temporary string reads and writes its
// text
#[test]
fn a_pointer_reaches_a_builtins_string() {
    let run = on_ftes_opcodes(
        "string(float value) ftos = #26;\n\
         void() ticker = { string text = ftos(7); int *at = (int *)text; self.frags = *at; \
         *at = 57i; if (text == \"9\") self.health = 1; };\n",
    );
    assert_eq!(run.world.float(2, "frags"), f32::from(b'7'));
    assert_eq!(run.world.float(2, "health"), 1.0);
}

// spec FTEBI-11.7: a file left open is closed when the program ends, and the console says so for
// one that is written
// spec FTEBI-11.13: no connection is opened
#[test]
fn a_file_left_open_is_closed_at_the_end() {
    let files = Rc::new(MemorySystem::new(b"mod", &[("read.txt", b"text")]));
    let system: Rc<dyn System> = Rc::<MemorySystem>::clone(&files);
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        system: Host::new(system),
        ..LoadOptions::default()
    };
    let mut run = on_fteqw(
        "float(string name, float mode, ...) fopen = #110;\n\
         void(float file, string text) fputs = #113;\n\
         void() ticker = { self.frags = fopen(\"tcp://example.invalid\", -1); \
         fopen(\"read.txt\", 0); fputs(fopen(\"written.txt\", 2), \"kept\"); };\n",
        options,
    );
    assert_eq!(run.world.float(2, "frags"), -1.0);
    assert_eq!(files.read(b"data/written.txt"), None);
    run.world.shut_down_server();
    assert_eq!(files.read(b"data/written.txt"), Some(b"kept".to_vec()));
    let console = String::from_utf8_lossy(&run.world.server.console_out);
    assert!(
        console.contains("qc file data/written.txt was still open\n"),
        "{console}"
    );
    assert!(!console.contains("read.txt was"), "{console}");
}

/// What the ticker's `calls` leave: the run, or the error they end it with.
fn after_calls(calls: &str, files: &Rc<MemorySystem>) -> Result<Running, WorldError> {
    let source = format!(
        "entity() spawn = #14;\nentity(entity) nextent = #47;\nvoid(entity) remove = #15;\n\
         entity(entity from, optional entity to) copyentity = #400;\n\
         entity(float number, optional __out float was) respawnedict = #0;\n\
         float(entity e, float how) entityprotection = #0;\n\
         float(entity e, string s, optional float offset) parseentitydata = #613;\n\
         string(entity e) generateentitydata = #0;\n\
         void(entity e) eprint = #31;\nvoid() coredump = #28;\n\
         float(string name, float mode, ...) fopen = #110;\nvoid(float file) fclose = #111;\n\
         void(float file, entity e) writetofile = #0;\n\
         .float t_float, drawflags, Version, dimension_see; .string t_name; .entity t_entity;\n\
         .vector t_vector;\n\
         void() call = {{ {calls} }};\n\
         void() ticker = {{ self.think = call; self.nextthink = time + 0.15; }};\n"
    );
    let system: Rc<dyn System> = Rc::<MemorySystem>::clone(files);
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        system: Host::new(system),
        ..LoadOptions::default()
    };
    let mut run = on_fteqw(&source, options);
    run.frames(1, 0.1)?;
    Ok(run)
}

fn console_after(calls: &str) -> String {
    let files = Rc::new(MemorySystem::new(b"data", &[]));
    let run = after_calls(calls, &files).unwrap();
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

// spec FTEBI-15.1: without a free number the server ends
// spec FTEBI-15.7: so does a number past the most
#[test]
fn a_program_that_makes_too_many_entities_ends_the_server() {
    let files = Rc::new(MemorySystem::new(b"data", &[]));
    let error = |calls| after_calls(calls, &files).err().unwrap().to_string();
    let full = error("while (1) spawn();");
    assert!(
        full.contains("ED_Alloc: no free edicts (max is 8192)"),
        "{full}"
    );
    let past = error("respawnedict(8192);");
    assert!(past.contains("8192"), "{past}");
    after_calls("respawnedict(8191);", &files).unwrap();
}

// spec FTEBI-15.2: what a new entity starts with, and how often its number was used
#[test]
fn a_new_entity_has_ftes_values() {
    let text = console_after(
        "local entity e = respawnedict(100); eprint(e); remove(e); e = respawnedict(100); eprint(e);",
    );
    let first =
        "Entity 100:\n{\n\"drawflags\" \"96\"\n\"Version\" \"1\"\n\"dimension_see\" \"255\"\n}\n\n";
    assert!(text.contains(first), "{text}");
    assert!(text.contains(&first.replace("\"1\"", "\"2\"")), "{text}");
}

// spec FTEBI-15.8: what is protected is not written
// spec FTEBI-15.9: the world and players are not freed
// spec FTEBI-15.10: an entity that is free or protected is not copied to
#[test]
fn a_protected_entity_is_not_written() {
    let refused = |calls: &str, message: &str| {
        let files = Rc::new(MemorySystem::new(b"data", &[]));
        let text = match after_calls(calls, &files) {
            Ok(run) => String::from_utf8_lossy(&run.world.server.console_out).into_owned(),
            Err(error) => error.to_string(),
        };
        assert!(text.contains(message), "{calls}: {text}");
    };
    refused(
        "local entity e = spawn(); entityprotection(e, 1); e.t_float = 1;",
        "assignment to read-only entity",
    );
    refused(
        "local entity e = spawn(); entityprotection(e, 1); copyentity(self, e);",
        "PF_copyentity: destination is read-only",
    );
    refused(
        "local entity e = spawn(); remove(e); copyentity(self, e);",
        "PF_copyentity: destination is free",
    );
    refused(
        "local entity e = spawn(); remove(e); copyentity(e, self);",
        "PF_copyentity: source is free",
    );
    refused(
        "local entity e = spawn(); remove(e); entityprotection(e, 1);",
        "PF_entityprotection: entity is free",
    );
    refused("remove(nextent(world));", "cannot free player entities");
    refused(
        "entityprotection(world, 0); world.t_float = 1; eprint(world);",
        "t_float",
    );
}

// spec FTEBI-16.5: an entity goes to an open file as text
// spec FTEBI-16.6: a text that ends too early sets what there is
// spec FTEBI-16.8: a core has the functions, the globals and the entities
#[test]
fn a_program_writes_what_it_holds_to_files() {
    let files = Rc::new(MemorySystem::new(b"data", &[]));
    let run = after_calls(
        "local entity e = respawnedict(50); e.t_name = \"kept\"; e.t_vector = '1 2 3'; local float f = 2.5; \
         self.frags = parseentitydata(e, \"{ \\\"t_float\\\" \\\"4\\\" \"); \
         local float file = fopen(\"ent.txt\", 2); writetofile(file, e); fclose(file); coredump();",
        &files,
    )
    .unwrap();
    assert_eq!(run.world.float(2, "frags"), 0.0);
    let written = String::from_utf8(files.read(b"data/ent.txt").unwrap()).unwrap();
    for line in [
        "\"t_name\" \"kept\"\n",
        "\"t_float\" \"4\"\n",
        "\"t_vector\" \"1 2 3\"\n",
    ] {
        assert!(written.contains(line), "{written}");
    }
    let core = String::from_utf8(files.read(b"core.txt").unwrap()).unwrap();
    for part in [
        "general {\n\"maxprogs\" \"64\"\n",
        "stacktrace {\n//0 progs.dat\n\t\"0:call\" //",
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
    let options = || LoadOptions {
        profile: EngineProfile::Fteqw,
        ..LoadOptions::default()
    };
    let commands = |calls: &str| {
        let source = format!(
            "void(string text, ...) localcmd = #46;\nstring(string text, ...) strcat = #115;\n\
             void() call = {{ {calls} }};\n\
             void() ticker = {{ self.think = call; self.nextthink = time + 0.05; }};\n"
        );
        let run = on_fteqw(&source, options());
        run.world.server.builtins.engine().command_buffer.clone()
    };
    assert_eq!(commands("localcmd(\"echo \", \"a\\n\");"), b"echo a\n");
    assert_eq!(
        commands("localcmd(\"host_framerate 0\\n\");"),
        b"sv_mintic 0\n"
    );
    let long = "local string s = \"0123456789abcdef\"; local float i; \
                for (i = 0; i < 11; i++) s = strcat(s, s); localcmd(s); localcmd(s);";
    assert_eq!(commands(long).len(), 32768);
}

// spec MOVE-6.1: the random source starts at state 1
// spec MOVE-6.2: each frame draws one value and discards it before its server frame
#[test]
fn the_random_source_starts_at_one_and_each_frame_draws_once() {
    let source = "void() tick = { self.frags = random(); self.nextthink = time + 0.001; };\n\
                  void() ticker = { self.frags = random(); self.think = tick; \
                  self.nextthink = time; };\n";
    let mut run = run_on(&ledge(), source, &entity("ticker", "0 0 0", ""));
    let mut rng = Rng::new(1);
    let draws: Vec<u32> = (0..5).map(|_| rng.next_rand()).collect();
    assert_eq!(run.world.float(2, "frags"), random(draws[0]));
    run.frames(1, FRAME).unwrap();
    assert_eq!(
        run.world.float(2, "frags"),
        random(draws[2]),
        "draw 1 was the frame's"
    );
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(2, "frags"), random(draws[4]));
}

// spec PHYS-6.5: gravity is taken from the velocity in double and rounded to float once
#[test]
fn gravity_rounds_once() {
    let source = "void() thrown = { self.movetype = 6; self.solid = 2; \
                  setsize(self, '-1 -1 -1', '1 1 1'); setorigin(self, self.origin); \
                  self.velocity = '0 0 -66.666664'; };\n";
    let mut run = run_on(&ledge(), source, &entity("thrown", "50 0 1000", ""));
    run.frames(1, FRAME).unwrap();
    let z = run.world.vector(2, "velocity")[2];
    // -66.666664 - 800/72 in double is -77.777775, which rounds to the float -77.77778;
    // rounding the fall first gives -77.77777.
    assert_eq!(z.to_bits(), (-77.777_78_f32).to_bits(), "{z}");
}

// spec PHYS-9.7: the punch fades by 10*host_frametime taken in double
#[test]
fn the_punch_fades_in_double() {
    let put = "setorigin(self, '0 0 200'); self.punchangle = '1.4444445 0 0';";
    let mut run = player(&ledge(), put, "", "");
    run.world
        .set_command(crate::ClientId::FIRST, UserCmd::default());
    run.frames(1, FRAME).unwrap();
    let punch = run.world.vector(P, "punchangle")[0];
    // 1.4444445 - 10/72 in double rounds to 1.3055557; in float it would be 1.3055556.
    assert_eq!(punch.to_bits(), 1.305_555_7_f32.to_bits(), "{punch}");
}

// spec PHYS-11.1: a string command is read in the next frame, its name in any case
// spec PHYS-11.3: god and notarget toggle their flags, noclip and fly the movetype, each saying
// which way
#[test]
fn the_cheats_toggle_and_say_so() {
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", "");
    let flags = |run: &Running| float_to_int(run.world.float(P, "flags"));
    let before = flags(&run);
    run.world.client_command(crate::ClientId::FIRST, "GOD");
    assert_eq!(flags(&run), before, "not until the frame");
    run.frames(1, FRAME).unwrap();
    assert_eq!(flags(&run), before | 64);
    assert!(printed(&mut run, b"godmode ON\n"));
    run.world.client_command(crate::ClientId::FIRST, "god");
    run.world.client_command(crate::ClientId::FIRST, "notarget");
    run.frames(1, FRAME).unwrap();
    assert_eq!(flags(&run), (before & !64) | 128);
    assert!(printed(&mut run, b"godmode OFF\n"));
    run.world.client_command(crate::ClientId::FIRST, "noclip");
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "movetype"), 8.0);
    assert!(printed(&mut run, b"noclip ON\n"));
    run.world.client_command(crate::ClientId::FIRST, "fly");
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "movetype"), 5.0);
    run.world.client_command(crate::ClientId::FIRST, "fly");
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "movetype"), 3.0);
    assert!(printed(&mut run, b"flymode OFF\n"));
}

// spec PHYS-11.2: in deathmatch the cheats do nothing
// spec PHYS-11.1: a command the prefixes do not allow, or one with a space before it, is not
// run, and one the server does not have does nothing
#[test]
fn deathmatch_and_unknown_commands_change_nothing() {
    let mut run = player(
        &ledge(),
        "setorigin(self, '0 0 200'); deathmatch = 1;",
        "",
        "",
    );
    let flags = run.world.float(P, "flags");
    for command in ["god", "noclip", "give h 5", "godx", ""] {
        run.world.client_command(crate::ClientId::FIRST, command);
    }
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "flags"), flags);
    assert_eq!(run.world.float(P, "movetype"), 3.0);
    assert_eq!(run.world.float(P, "health"), 100.0);
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", "");
    for command in [" god", "noclip;god", "sv_gravity 5"] {
        run.world.client_command(crate::ClientId::FIRST, command);
    }
    run.frames(1, FRAME).unwrap();
    assert_eq!(
        float_to_int(run.world.float(P, "flags")) & 64,
        0,
        "no godmode"
    );
    assert_eq!(
        run.world.float(P, "movetype"),
        3.0,
        "noclip;god is one unknown word"
    );
}

// spec PHYS-11.6: give is read by its first character, and `give all` gives nothing, id's
// Host_Give_f having no case for `a`: nor does it send an impulse, as vkQuake's does
#[test]
fn give_all_gives_nothing() {
    let mut run = player(
        &ledge(),
        "setorigin(self, '0 0 200'); self.items = 0;",
        "",
        "",
    );
    run.world.client_command(crate::ClientId::FIRST, "give all");
    run.frames(1, FRAME).unwrap();
    let w = &run.world;
    assert_eq!(w.float(P, "items"), 0.0);
    assert_eq!(w.float(P, "health"), 100.0);
    assert_eq!(w.float(P, "ammo_shells"), 0.0);
    assert_eq!(w.float(P, "impulse"), 0.0);
}

// spec PHYS-8.2: a client in noclip moves by frametime * velocity and writes nothing else of its
// own: its oldorigin stays as QuakeC left it
#[test]
fn a_noclip_client_keeps_its_oldorigin() {
    let mut run = player(
        &ledge(),
        "setorigin(self, '0 0 200'); self.movetype = 8; self.oldorigin = '1 2 3';",
        "self.velocity = '100 0 0';",
        "",
    );
    let before = run.world.vector(P, "origin")[0];
    run.frames(3, FRAME).unwrap();
    assert!(run.world.vector(P, "origin")[0] > before, "it moved");
    assert_eq!(run.world.vector(P, "oldorigin"), [1.0, 2.0, 3.0]);
}

// spec PHYS-11.6: give sets ammunition and health to the number and adds a weapon by digit
#[test]
fn give_gives() {
    let mut run = player(
        &ledge(),
        "setorigin(self, '0 0 200'); self.items = 0;",
        "",
        "",
    );
    for command in [
        "give h 250",
        "give s 30",
        "give n 40",
        "give r 5",
        "give c 9",
        "give 3",
    ] {
        run.world.client_command(crate::ClientId::FIRST, command);
    }
    run.frames(1, FRAME).unwrap();
    let w = &run.world;
    assert_eq!(w.float(P, "health"), 250.0);
    assert_eq!(
        [
            w.float(P, "ammo_shells"),
            w.float(P, "ammo_nails"),
            w.float(P, "ammo_rockets"),
            w.float(P, "ammo_cells")
        ],
        [30.0, 40.0, 5.0, 9.0]
    );
    assert_eq!(w.float(P, "items"), 2.0, "give 3: IT_SHOTGUN << 1");
}

// spec PHYS-11.7: name sets the netname, cut to 15 bytes; color sets team to bottom + 1
#[test]
fn name_and_color_change_the_player() {
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", "");
    run.world
        .client_command(crate::ClientId::FIRST, "name abcdefghijklmnopqrst");
    run.world
        .client_command(crate::ClientId::FIRST, "color 3 20");
    run.frames(1, FRAME).unwrap();
    let progs = qc_progs::Progs::read(&run.progs).unwrap();
    let fields = run.world.edict_fields(&progs, P).unwrap();
    let netname = fields.iter().find(|f| f.name == "netname").unwrap();
    assert_eq!(
        netname.value,
        crate::QcValue::String(b"abcdefghijklmno".to_vec())
    );
    // 20 & 15 is 4, at most 13: team 5.
    assert_eq!(run.world.float(P, "team"), 5.0);
}

// spec PHYS-11.8: pause stops the physics and the client's think until it is sent again
#[test]
fn pause_stops_the_game() {
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", "");
    run.world.client_command(crate::ClientId::FIRST, "pause");
    run.frames(1, FRAME).unwrap();
    let time = run.world.time();
    assert!(printed(&mut run, b"player paused the game\n"));
    run.frames(3, FRAME).unwrap();
    assert_eq!(run.world.time(), time, "the clock stands");
    run.world.client_command(crate::ClientId::FIRST, "pause");
    run.frames(1, FRAME).unwrap();
    assert!(run.world.time() > time);
}

// spec PHYS-11.9: in single player, with the keys going to the console or a menu, the clock
// stands and the physics and the client's think do not run; with them back on the game, the
// game goes on
#[test]
fn the_console_or_a_menu_pauses_the_game() {
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", "");
    run.frames(1, FRAME).unwrap();
    let time = run.world.time();
    run.world.set_focus(crate::KeyFocus::Elsewhere);
    run.frames(3, FRAME).unwrap();
    assert_eq!(run.world.time(), time, "the clock stands");
    run.world.set_focus(crate::KeyFocus::Game);
    run.frames(1, FRAME).unwrap();
    assert!(run.world.time() > time);
}

// spec PHYS-10.7: commands sent before the client spawns are read once it is active, and the
// signon's own commands spawn it
#[test]
fn commands_before_the_spawn_are_kept() {
    let more = "void() SetNewParms = { parm1 = 7; };\n";
    let put = "self.frags = parm1; self.movetype = 0; setorigin(self, '0 0 100');";
    let progs = super::player_progs(put, "", more);
    let mut run = super::running_from(
        &ledge(),
        progs,
        "",
        Vec::new(),
        crate::LoadOptions::default(),
    );
    run.world.client_command(crate::ClientId::FIRST, "god");
    run.frames(1, FRAME).unwrap();
    assert!(
        !printed(&mut run, b"godmode"),
        "not read before the client connects"
    );
    run.world.connect_next_frame(crate::ClientId::FIRST);
    run.world.client_command(crate::ClientId::FIRST, "prespawn");
    run.frames(1, FRAME).unwrap();
    assert!(
        printed(&mut run, b"godmode ON\n"),
        "god, sent before the client connected, was read once it was"
    );
    run.world.client_command(crate::ClientId::FIRST, "spawn ");
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "frags"), 7.0, "spawned");
    // Host_Spawn_f clears the edict, so the godmode set before is gone.
    assert_eq!(float_to_int(run.world.float(P, "flags")) & 64, 0);
}

// spec PHYS-11.4: kill runs ClientKill on a living player, and only says so on a dead one
#[test]
fn kill_runs_client_kill() {
    let more = "void() ClientKill = { self.frags = self.frags + 1; };\n";
    let mut run = player(&ledge(), "setorigin(self, '0 0 200');", "", more);
    run.world.client_command(crate::ClientId::FIRST, "kill");
    run.frames(1, FRAME).unwrap();
    assert_eq!(run.world.float(P, "frags"), 1.0);
    let mut dead = player(
        &ledge(),
        "setorigin(self, '0 0 200'); self.health = 0;",
        "",
        more,
    );
    dead.world.client_command(crate::ClientId::FIRST, "kill");
    dead.frames(1, FRAME).unwrap();
    assert_eq!(dead.world.float(P, "frags"), 0.0);
    assert!(printed(&mut dead, b"Can't suicide -- allready dead!\n"));
}

// spec PHYS-11.5: once spawned, prespawn and spawn do nothing, and say changes no edict
#[test]
fn a_spawned_client_cannot_spawn_again() {
    let put = "self.frags = self.frags + 1; setorigin(self, '0 0 200');";
    let mut run = player(&ledge(), put, "", "");
    let frags = run.world.float(P, "frags");
    for command in ["prespawn", "spawn ", "say hello"] {
        run.world.client_command(crate::ClientId::FIRST, command);
    }
    run.frames(1, FRAME).unwrap();
    assert_eq!(
        run.world.float(P, "frags"),
        frags,
        "PutClientInServer ran once"
    );
}

// spec PHYS-10.8: connecting sends _cl_name and _cl_color before spawn, so a name and colour
// the startup text set are the spawned player's
#[test]
fn the_startup_name_and_color_reach_the_player() {
    let progs_bytes = super::player_progs("", "", "");
    let options = crate::LoadOptions {
        startup: b"name Ranger; color 4 3".to_vec(),
        ..crate::LoadOptions::default()
    };
    let run = super::player_from(&ledge(), progs_bytes, options);
    let progs = qc_progs::Progs::read(&run.progs).unwrap();
    let fields = run.world.edict_fields(&progs, P).unwrap();
    let netname = fields.iter().find(|f| f.name == "netname").unwrap();
    assert_eq!(netname.value, crate::QcValue::String(b"Ranger".to_vec()));
    assert_eq!(run.world.float(P, "team"), 4.0, "bottom 3, team 4");
    let plain = player(&ledge(), "", "", "");
    let fields = plain.world.edict_fields(&progs, P).unwrap();
    let netname = fields.iter().find(|f| f.name == "netname").unwrap();
    assert_eq!(netname.value, crate::QcValue::String(b"player".to_vec()));
}
