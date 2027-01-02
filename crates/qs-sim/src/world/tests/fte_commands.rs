// SPDX-License-Identifier: GPL-3.0-or-later

//! What a program under FTEQW is told of what its players and the console do (FTEBI-38), and the
//! builtins that run commands (FTEBI-39).

use std::rc::Rc;

use qc_builtins::system::{Host, MemorySystem};
use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};
use qc_vm::convert::float_to_int;

use super::{P, PLAYER_SIZE, Running, bsp, compile_for_fteqw, ledge, quake_on, running_from};
use crate::clients::connection::NetAdr;
use crate::debug::Debugger;
use crate::world::quakeworld::tests::{
    checked_models, first, frames, quake_world_progs_with, second, settled_with, sign_on,
};
use crate::{ClientId, HostCommand, LoadOptions, MaxPlayers, Signon, World};

const TIC: f64 = 0.05;
/// `IT_ROCKET_LAUNCHER`.
const ROCKET_LAUNCHER: i32 = 32;

/// The builtins that the programs here use.
const BUILTINS: &str = "void(string s, ...) print = #0;\n\
    void(string s, ...) localcmd = #46;\n\
    void(entity e, string s) clientcommand = #440;\n\
    void(entity e, string s) redirectcmd = #0;\n\
    float(string s) tokenize_console = #0;\n\
    string(float n) argv = #442;\n\
    string(string name) cvar_string = #448;\n\
    void(string name, optional string about) registercommand = #0;\n\
    void() executecommand = #0;\n\
    string(string text) readcmd = #0;\n\
    entity(entity e) nextent = #0;\n\
    void(.string field) teamfield = #0;\n\
    void(entity e, float state) openportal = #0;\n";

/// A game of a program with `more`, whose player has entered.
fn game(more: &str) -> Running {
    game_with(more, &[], LoadOptions::default())
}

fn game_with(more: &str, settings: &[(&str, &str)], options: LoadOptions) -> Running {
    let mut run = loaded(more, settings, options);
    run.connect();
    run.frames(1, TIC).unwrap();
    printed(&mut run);
    heard(&mut run);
    run
}

/// The level of the program, with no player yet.
fn loaded(more: &str, settings: &[(&str, &str)], options: LoadOptions) -> Running {
    let source = format!(
        "{BUILTINS}{more}\nvoid() PutClientInServer = {{ self.health = 100; self.solid = 3; \
         self.movetype = 3; self.view_ofs = '0 0 22'; {PLAYER_SIZE} }};\n"
    );
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..options
    };
    running_from(
        &ledge(),
        compile_for_fteqw(&source),
        "",
        Vec::new(),
        options,
    )
}

/// What the server's console printed since the last call.
fn printed(run: &mut Running) -> String {
    let out = core::mem::take(&mut run.world.server.console_out);
    String::from_utf8_lossy(&out).into_owned()
}

/// What the first client was sent since the last call.
fn heard(run: &mut Running) -> String {
    let packets = run.world.take_messages(ClientId::FIRST).packets.concat();
    String::from_utf8_lossy(&packets).into_owned()
}

/// What the client reads and the server prints when the client gives the command `text`.
fn says(run: &mut Running, text: &str) -> (String, String) {
    run.world.client_command(ClientId::FIRST, text);
    run.frames(1, TIC).unwrap();
    (heard(run), printed(run))
}

/// What the server prints when its console is given `text`.
fn console(run: &mut Running, text: &str) -> String {
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.console(text);
    run.world.execute_console(&progs);
    printed(run)
}

// spec FTEBI-38.1, FTEBI-38.2: a program does a client's commands itself, but not those that
// connect it, and hands the others back with `clientcommand`
#[test]
fn a_program_parses_its_clients_commands() {
    let mut run = game(
        "void(string text) SV_ParseClientCommand = { tokenize_console(text); \
         print(\"asked \", argv(0), \" \", self.netname, \"\\n\"); \
         if (argv(0) == \"god\" || argv(0) == \"name\") clientcommand(self, text); };",
    );
    let (sent, out) = says(&mut run, "say hello");
    assert!(!sent.contains("hello"), "the program said nothing: {sent}");
    assert_eq!(out, "asked say player\n");
    let (sent, out) = says(&mut run, "god");
    assert!(sent.contains("godmode ON\n"), "{sent}");
    assert_eq!(out, "asked god player\n", "asked once");
    let (_, out) = says(&mut run, "nothing_known 1");
    assert_eq!(out, "asked nothing_known player\n");
    let (_, out) = says(&mut run, "begin");
    assert_eq!(out, "", "the engine's own");
    assert_eq!(console(&mut run, "set pr_no_parsecommand 1\n"), "");
    let (sent, _) = says(&mut run, "say hello");
    assert!(sent.contains("hello"), "{sent}");
}

// spec FTEBI-38.1: without a function that knows it, a command is a bad one
#[test]
fn an_unknown_command_is_a_bad_one() {
    let mut run = game("");
    let (_, out) = says(&mut run, "nothing_known 1");
    assert_eq!(out, "Bad user command: nothing_known\n");
    let (_, out) = says(&mut run, "enablecsqc");
    assert_eq!(out, "", "the program alone is told of it");
}

// spec FTEBI-38.3: `GE_ClientCommand` is given the name of a command that the engine does not
// know, and the rest, and says whether it does
#[test]
fn a_program_knows_commands_that_the_engine_does_not() {
    let mut run = game(
        "float(string name, string rest) GE_ClientCommand = { \
         print(name, \"|\", rest, \"|\", argv(1), \"\\n\"); return name == \"mine\"; };",
    );
    assert_eq!(says(&mut run, "mine a b").1, "mine|a b|a\n");
    let (_, out) = says(&mut run, "other a");
    assert_eq!(out, "other|a|a\nBad user command: other\n");
    let (sent, out) = says(&mut run, "say hello");
    assert!(sent.contains("hello"), "{sent}");
    assert_eq!(out, "", "the engine knows this one");
}

// spec FTEBI-38.4: `ChatMessage` is asked only while `pr_imitatemvdsv` is below 0
#[test]
fn a_program_says_what_its_clients_say() {
    let chat = "float(string text, float team) ChatMessage = { \
                print(\"[\", text, \"] \", ftos(team), \"\\n\"); return text == \"mine\"; };";
    let more = format!("string(float value) ftos = #26;\n{chat}");
    let mut run = game_with(&more, &[("pr_imitatemvdsv", "-1")], LoadOptions::default());
    let (sent, out) = says(&mut run, "say \"mine\"");
    assert_eq!(out, "[mine] 0\n");
    assert!(!sent.contains("mine"), "{sent}");
    let (sent, out) = says(&mut run, "say_team yours");
    assert_eq!(out, "[yours] 1\n");
    assert!(sent.contains("yours"), "{sent}");
    let mut run = game(&more);
    let (sent, out) = says(&mut run, "say mine and yours");
    assert_eq!(out, "");
    assert!(sent.contains("mine and yours"), "{sent}");
    let (sent, _) = says(&mut run, "say");
    assert!(!sent.contains("player: "), "{sent}");
}

// spec FTEBI-38.5: the program knows what the console does not
#[test]
fn a_program_knows_console_commands() {
    let mut run = game(
        "float(string text) ConsoleCmd = { tokenize_console(text); \
         print(\"asked \", text, \"\\n\"); return argv(0) == \"mine\"; };",
    );
    assert_eq!(console(&mut run, "mine 1 2\n"), "asked mine 1 2\n");
    assert_eq!(
        console(&mut run, "other\n"),
        "asked other\nUnknown command \"other\"\n"
    );
    assert_eq!(console(&mut run, "echo hi\n"), "hi\n");
    assert_eq!(console(&mut run, "set cmd_gamecodelevel 50\n"), "");
    assert_eq!(console(&mut run, "mine 1\n"), "Unknown command \"mine\"\n");
}

// spec FTEBI-38.6: a program hears what changed, unless `pr_imitatemvdsv` is below 0
#[test]
fn a_program_hears_that_info_changed() {
    let more = "void(string key, string old, string value) UserInfo_Changed = { \
                print(self.netname, \" \", key, \" [\", old, \"] [\", value, \"]\\n\"); };\n\
                void(string key, string old, string value) localinfoChanged = { \
                print(key, \" [\", old, \"] [\", value, \"]\\n\"); };";
    let mut run = game(more);
    assert_eq!(says(&mut run, "setinfo hat red").1, "player hat [] [red]\n");
    assert_eq!(says(&mut run, "setinfo hat red").1, "", "nothing changed");
    assert_eq!(
        says(&mut run, "setinfo hat blue").1,
        "player hat [red] [blue]\n"
    );
    assert_eq!(
        console(&mut run, "localinfo rules hard\n"),
        "rules [] [hard]\n"
    );
    let settings = [("pr_imitatemvdsv", "-1")];
    let mut run = game_with(more, &settings, LoadOptions::default());
    assert_eq!(says(&mut run, "setinfo hat red").1, "");
}

// spec FTEBI-38.8: a client that the program refuses does not enter
#[test]
fn a_program_refuses_a_client() {
    let more = "string(string from, string about, string features) SV_CheckRejectConnection = { \
                print(from, \"\\n\"); print(features, \"\\n\"); if (cvar_string(\"shut\") == \"1\") \
                return \"No room\"; return \"\"; };";
    for (shut, is_in) in [("0", true), ("1", false)] {
        let mut run = loaded(more, &[], LoadOptions::default());
        console(&mut run, &format!("set shut {shut}\n"));
        let bytes = run.progs.clone();
        let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
        let entered = run.world.connect(&progs).unwrap();
        assert_eq!(entered, is_in.then_some(ClientId::FIRST));
        assert_eq!(run.world.server.clients.is_active(ClientId::FIRST), is_in);
        assert_eq!(run.world.float(P, "health") > 0.0, is_in, "{shut}");
        let out = printed(&mut run);
        let features = "QLoopBack\n\\basicprotocol\\fitz666\\maxsounds\\4096\\maxmodels\\16384";
        assert!(out.starts_with(features), "{out}");
        assert!(out.contains("\\PEXT_CSQC\\1"), "{out}");
        assert_eq!(out.contains("No room\n"), !is_in, "{out}");
        if !is_in {
            let came_back = run.world.connect_in(&progs, ClientId::FIRST);
            assert!(!came_back.unwrap(), "nor does one that comes back");
            assert_eq!(run.world.float(P, "health"), 0.0);
        }
    }
}

// spec FTEBI-38.9: the end of the level is told once
#[test]
fn a_program_is_told_once_that_its_level_ends() {
    let mut run = game("void() SV_Shutdown = { print(\"bye\\n\"); };");
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    run.world.tell_level_ends(&progs);
    run.world.tell_level_ends(&progs);
    assert_eq!(printed(&mut run), "bye\n");
    let mut run = game("void() SV_Shutdown = { print(\"bye\\n\"); };");
    run.world.shut_down_server();
    run.world.tell_level_ends(&progs);
    assert_eq!(printed(&mut run), "", "no level runs");
}

// spec FTEBI-38.9: a level that is still loading ends too; the program chooses no level as its own
// ends, and no breakpoint stops it
#[test]
fn a_program_ends_as_it_loads() {
    let source = format!(
        "{BUILTINS}void(string map) changelevel = #70;\n\
         void() SV_Shutdown = {{ changelevel(\"other\"); print(\"bye\\n\"); }};"
    );
    let bytes = compile_for_fteqw(&source);
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let options = LoadOptions {
        profile: quake_on(Engine::Fteqw),
        ..LoadOptions::default()
    };
    let mut world =
        World::prepare(&progs, "test", &bsp(&ledge()), Rc::new(|_| None), options).unwrap();
    let mut debugger = Debugger::new(Vec::new());
    debugger.stop_at_first();
    world.set_debugger(Some(debugger));
    world.tell_level_ends(&progs);
    assert_eq!(world.server.console_out, b"bye\n");
    assert!(world.debugger().is_some(), "the next run may stop");
    assert_eq!(world.server.builtins.engine().command_buffer, b"");
}

// spec FTEBI-38.5: no breakpoint stops a command of the console half way
#[test]
fn a_console_command_runs_to_its_end() {
    let mut run = game("float(string text) ConsoleCmd = { print(\"asked\\n\"); return 1; };");
    let mut debugger = Debugger::new(Vec::new());
    debugger.stop_at_first();
    run.world.set_debugger(Some(debugger));
    assert_eq!(console(&mut run, "mine\n"), "asked\n");
}

// spec FTEBI-38.10: FTEQW's cheats, which need `sv_cheats` in a game for several
#[test]
fn a_clients_cheats() {
    let mut run = game("");
    let mut gives = |text: &str, line: &str| {
        let (sent, _) = says(&mut run, text);
        assert!(sent.contains(line), "{text}: {sent}");
        let field = |name| run.world.float(P, name);
        (field("movetype"), field("solid"))
    };
    assert_eq!(gives("noclip", "noclip ON\n"), (8.0, 1.0));
    assert_eq!(gives("noclip", "noclip OFF\n"), (3.0, 3.0));
    assert_eq!(gives("fly", "flymode ON\n").0, 5.0);
    assert_eq!(gives("fly", "flymode OFF\n").0, 3.0);
    gives("notarget", "notarget ON\n");
    gives("give x 1", "give: unknown item\n");
    gives("give h", "give: unknown item\n");
    gives("give 7", "");
    gives("setpos 1 2", "setpos ");
    assert_eq!(gives("setpos 8 16 90", "noclip on\n").0, 8.0);
    assert_eq!(run.world.vector(P, "origin"), [8.0, 16.0, 90.0]);
    let items = float_to_int(run.world.float(P, "items"));
    assert_eq!(items & ROCKET_LAUNCHER, ROCKET_LAUNCHER);
    says(&mut run, "give h 250");
    assert_eq!(run.world.float(P, "health"), 250.0);
    says(&mut run, "setpos 8 16 90 10 20 0");
    assert_eq!(run.world.vector(P, "angles"), [10.0, 20.0, 0.0]);

    // A dead player that stops flying through walls is solid to nothing.
    says(&mut run, "noclip");
    says(&mut run, "noclip");
    assert_eq!(run.world.float(P, "movetype"), 8.0);
    run.world.set_float_field(P, "health", 0.0);
    says(&mut run, "noclip");
    assert_eq!(run.world.float(P, "solid"), 0.0);

    let several = LoadOptions {
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let mut run = game_with("", &[], several.clone());
    for cheat in ["god", "noclip", "give h 5", "setpos"] {
        let (sent, _) = says(&mut run, cheat);
        assert!(sent.contains("Cheats are not allowed on this server\n"));
    }
    let mut run = game_with("", &[("sv_cheats", "1")], several);
    assert!(says(&mut run, "god").0.contains("godmode ON\n"));
}

// spec FTEBI-38.11: what a client says of itself, and what it may not say
#[test]
fn a_client_says_what_it_is() {
    let mut run = game(".string playermodel, playerskin;");
    let (sent, _) = says(&mut run, "setinfo *star 1");
    assert!(sent.contains("setinfo: *star may not be changed mid-game\n"));
    let (sent, _) = says(&mut run, "setinfo a b c");
    assert!(sent.contains("usage: setinfo [ <key> <value> ]\n"));
    let (sent, _) = says(&mut run, "setinfo hat red");
    assert!(!sent.contains("setinfo"), "{sent}");
    let (sent, _) = says(&mut run, "setinfo");
    assert!(sent.contains("User info settings:\n"), "{sent}");
    assert!(sent.contains("\that                 red\n"), "{sent}");
    says(&mut run, "setinfo bottomcolor 4");
    assert_eq!(run.world.float(P, "team"), 5.0);
    let (sent, _) = says(&mut run, "rate 5000");
    assert!(sent.contains("rate is changed to 5000\n"), "{sent}");
    let (sent, _) = says(&mut run, "rate");
    assert!(sent.contains("Effective rate is "), "{sent}");
    let (sent, _) = says(&mut run, &format!("setinfo long {}", "x".repeat(8192)));
    assert!(sent.contains("limited to 8192 bytes"), "{sent}");
    // The longest text that is printed whole, and what is only counted.
    for (value, line) in [
        (
            "x".repeat(64),
            format!("\tpart                {}\n", "x".repeat(64)),
        ),
        (
            "x".repeat(65),
            "\tpart                <65 BYTES>\n".to_owned(),
        ),
        (
            "\"x\ty\"".to_owned(),
            "\tpart                <3 BYTES>\n".to_owned(),
        ),
    ] {
        says(&mut run, &format!("setinfo part {value}"));
        let (sent, _) = says(&mut run, "setinfo");
        assert!(sent.contains(&line), "{line}: {sent}");
    }
    // A text as long as the key and the text that it replaces is not too long.
    says(&mut run, &format!("setinfo long {}", "x".repeat(4090)));
    let (sent, _) = says(&mut run, &format!("setinfo long {}", "y".repeat(4096)));
    assert!(!sent.contains("limited"), "{sent}");
    let (sent, _) = says(&mut run, &format!("setinfo long {}", "z".repeat(4103)));
    assert!(sent.contains("limited to 8192 bytes"), "{sent}");
    for n in 0..130 {
        says(&mut run, &format!("setinfo key{n} 1"));
    }
    let (sent, _) = says(&mut run, "setinfo more 1");
    assert!(sent.contains("limited to 128 keys"), "{sent}");
}

// spec FTEBI-38.11: a client names its engine until it enters
#[test]
fn a_client_names_its_engine_as_it_enters() {
    let mut run = loaded("", &[], LoadOptions::default());
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    for stage in [Signon::Connect, Signon::Prespawn] {
        run.world.signon(&progs, ClientId::FIRST, stage).unwrap();
    }
    // What it is told waits until it has entered.
    let mut sent = says(&mut run, "setinfo *ver mine").0;
    sent += &says(&mut run, "setinfo *other mine").0;
    for stage in [Signon::Spawn, Signon::Begin] {
        run.world.signon(&progs, ClientId::FIRST, stage).unwrap();
    }
    run.frames(1, TIC).unwrap();
    sent += &heard(&mut run);
    assert!(sent.contains("*other may not be changed"), "{sent}");
    assert!(!sent.contains("*ver may not be changed"), "{sent}");
    let sent = says(&mut run, "setinfo *ver other").0;
    assert!(sent.contains("*ver may not be changed"), "{sent}");
    let sent = says(&mut run, "setinfo").0;
    assert!(sent.contains("\t*ver                mine\n"), "{sent}");
}

// spec FTEBI-38.11: the two fields of a player's look follow its keys, each its own
#[test]
fn a_players_look_is_in_its_fields() {
    let mut run = game(
        ".string playermodel, playerskin;\n\
         float(string text) ConsoleCmd = { self = nextent(world); \
         print(self.playermodel, \"|\", self.playerskin, \"\\n\"); return 1; };",
    );
    says(&mut run, "setinfo model zombie");
    assert_eq!(console(&mut run, "go\n"), "zombie|\n");
    says(&mut run, "setinfo skin 3");
    assert_eq!(console(&mut run, "go\n"), "zombie|3\n");
}

// spec FTEBI-39.1: `clientcommand` is done after the function that gives it, and the program is
// not asked about it
#[test]
fn a_program_gives_a_clients_command() {
    let mut run = game(
        "void(string text) SV_ParseClientCommand = { print(\"asked\\n\"); };\n\
         void() PlayerPostThink = { if (self.frags) return; self.frags = 1; \
         clientcommand(self, \"god\"); self.ammo_shells = self.flags & 64; };",
    );
    run.world.set_float_field(P, "frags", 0.0);
    run.world.set_float_field(P, "flags", 0.0);
    run.frames(1, TIC).unwrap();
    assert_eq!(run.world.float(P, "ammo_shells"), 0.0, "not yet");
    assert!(heard(&mut run).contains("godmode ON\n"));
    assert_eq!(printed(&mut run), "");
}

// spec FTEBI-39.2: the client reads what the console prints, and the server's console does not
// have it
#[test]
fn a_client_reads_what_the_console_prints() {
    let mut run = game(
        "void() PlayerPostThink = { if (self.frags) return; self.frags = 1; \
         redirectcmd(self, \"echo hello there\"); redirectcmd(self, \"changelevel other\"); };",
    );
    // Entering gave the commands once.
    assert!(run.world.take_host_command().is_some());
    run.world.set_float_field(P, "frags", 0.0);
    run.frames(1, TIC).unwrap();
    assert!(heard(&mut run).contains("hello there\n"));
    assert_eq!(printed(&mut run), "");
    let left = run.world.take_host_command();
    assert!(
        matches!(left, Some(HostCommand::Changelevel { ref map, .. }) if map == "other"),
        "{left:?}"
    );
}

// spec FTEBI-39.2: a text longer than half of FTE's backbuffer comes in pieces
#[test]
fn a_client_reads_a_long_text() {
    let long = "x".repeat(1000);
    let more = format!(
        "void() PlayerPostThink = {{ if (self.frags) return; self.frags = 1; \
         redirectcmd(self, \"echo {long}\"); }};"
    );
    let mut run = game(&more);
    run.world.set_float_field(P, "frags", 0.0);
    run.frames(1, TIC).unwrap();
    let sent = heard(&mut run);
    let pieces: Vec<usize> = sent
        .split(|c| c != 'x')
        .map(str::len)
        .filter(|length| *length > 1)
        .collect();
    assert_eq!(pieces, [600, 400]);
}

/// What the program prints when the console is given `go`, which does `body`.
fn go(body: &str, more: &str) -> String {
    let mut run = game(&format!(
        "{more}float(string text) ConsoleCmd = {{ if (text != \"go\") return 0; {body} return 1; }};"
    ));
    console(&mut run, "go\n")
}

// spec FTEBI-39.3: the lines are done at once, up to the first that needs the whole server
#[test]
fn a_program_runs_the_console() {
    let printed = go(
        "localcmd(\"set mine 5\\necho one\\nmap nowhere\\necho two\\n\"); executecommand(); \
         print(cvar_string(\"mine\"), \"\\n\");",
        "",
    );
    assert_eq!(printed, "one\n5\n");
    let printed = go(
        "localcmd(\"alias mine echo one\\nmine\\necho two\\n\"); executecommand();",
        "",
    );
    assert_eq!(printed, "one\ntwo\n");
}

// spec FTEBI-39.4: `readcmd` gives what a command prints
#[test]
fn a_program_reads_what_a_command_prints() {
    let body = "print(\"<\", readcmd(\"echo one\\n\"), \">\\n\");";
    assert_eq!(go(body, ""), "<one\nPF_readcmd: echo one\n\n>\n");
}

// spec FTEBI-39.4: a line that only the whole server can do waits, and so does all after it
#[test]
fn a_program_reads_nothing_of_a_line_that_waits() {
    let body = "localcmd(\"map nowhere\\n\"); print(\"<\", readcmd(\"echo one\\n\"), \">\\n\");";
    assert_eq!(go(body, ""), "<PF_readcmd: echo one\n\n>\n");
}

// spec FTEBI-39.4: in a QuakeWorld game `status` is the one that an operator reads
#[test]
fn a_program_of_quakeworld_reads_the_status() {
    let rest = "void(string s) dprint = #25;\nstring(string text) readcmd = #0;\n\
        float(string text) UserCmd = { dprint(readcmd(\"status\\n\")); return 1; };\n";
    let (world, _) = quakeworld_reads(rest, &[("developer", "1")], &["mine"]);
    let out = String::from_utf8_lossy(&world.server.console_out).into_owned();
    assert!(out.contains("frags userid address         name "), "{out}");
    assert!(out.contains(" (s)\n"), "the spectator: {out}");
}

// spec FTEBI-39.5: a command that the program registers is its own before an alias's
#[test]
fn a_program_registers_a_command() {
    let mut run = game(
        "void() worldspawn = { precache_model(\"progs/player.mdl\"); \
         registercommand(\"mine\"); registercommand(\"echo\"); };\n\
         float(string text) ConsoleCmd = { print(\"asked \", text, \"\\n\"); return 0; };",
    );
    console(&mut run, "alias mine echo no\n");
    assert_eq!(console(&mut run, "mine\n"), "asked mine\n");
    assert_eq!(console(&mut run, "echo hi\n"), "hi\n", "the engine's");
}

// spec FTEBI-39.6: the field has the name of the player's team
#[test]
fn a_field_has_the_name_of_the_team() {
    let mut run = game(
        ".string side;\nvoid() worldspawn = { precache_model(\"progs/player.mdl\"); \
         teamfield(side); };\n\
         float(string text) ConsoleCmd = { print(\"[\", (nextent(world)).side, \"]\\n\"); \
         return 1; };",
    );
    says(&mut run, "setinfo bottomcolor 4");
    assert_eq!(console(&mut run, "go\n"), "[t4]\n");
}

// spec FTEBI-39.7: a portal's state goes to every client, in bytes when its number fits
#[test]
fn a_portal_opens() {
    let mut run = game(
        ".float style;\nfloat(string s) stof = #81;\nfloat(string text) ConsoleCmd = { self = nextent(world); \
         self.style = stof(text); openportal(self, 1); return 1; };",
    );
    let mut opened = |number: &str| {
        assert_eq!(console(&mut run, number), "");
        run.frames(1, TIC).unwrap();
        run.world.take_messages(ClientId::FIRST).packets.concat()
    };
    let holds = |sent: &[u8], part: &[u8]| sent.windows(part.len()).any(|at| at == part);
    assert!(holds(&opened("7\n"), &[62, 0xe1, 7, 0, 0]));
    assert!(holds(&opened("255\n"), &[62, 0xe1, 255, 0, 0]));
    assert!(holds(&opened("300\n"), &[62, 0xe3, 44, 1, 0, 0, 0, 0]));
}

// spec FTEBI-39.8: the commands of FTEQW's console that id's has not
#[test]
fn the_console_has_ftes_commands() {
    let mut run = game("");
    let mut value_after = |text: &str| {
        let out = console(&mut run, text);
        assert_eq!(out, "", "{text}");
        console(&mut run, "mine\n")
    };
    assert_eq!(value_after("set mine 5\n"), "\"mine\" is \"5\"\n");
    assert_eq!(value_after("inc mine\n"), "\"mine\" is \"6\"\n");
    assert_eq!(value_after("inc mine -2.5\n"), "\"mine\" is \"3.5\"\n");
    assert_eq!(value_after("toggle mine\n"), "\"mine\" is \"0\"\n");
    assert_eq!(value_after("toggle mine\n"), "\"mine\" is \"1\"\n");
    assert_eq!(value_after("toggle mine a b\n"), "\"mine\" is \"a\"\n");
    assert_eq!(value_after("toggle mine a b\n"), "\"mine\" is \"b\"\n");
    assert_eq!(
        value_after("seta mine two words // no\n"),
        "\"mine\" is \"two words\"\n"
    );
    assert_eq!(
        value_after("set mine \"set other 1\"\nvstr mine\n"),
        "\"mine\" is \"set other 1\"\n"
    );
    assert_eq!(console(&mut run, "other\n"), "\"other\" is \"1\"\n");
    assert_eq!(
        console(&mut run, "inc nothing\n"),
        "Unknown variable \"nothing\"\n"
    );
    assert_eq!(console(&mut run, "set mine\n"), "set mine <value>\n");
    assert_eq!(
        console(&mut run, "setfl mine\n"),
        "setfl mine <value> <a|u|s>\n"
    );
    assert_eq!(console(&mut run, "toggle\n"), "missing cvar name\n");
    assert_eq!(console(&mut run, "inc\n"), "inc <cvar> [value]\n");
    assert_eq!(
        console(&mut run, "localinfo a\n"),
        "usage: localinfo [ <key> <value> ]\n"
    );
    assert_eq!(console(&mut run, "localinfo *a 1\n"), "Can't set * keys\n");
    assert_eq!(console(&mut run, "localinfo a 1\n"), "");
    let listed = console(&mut run, "localinfo\n");
    assert_eq!(
        listed,
        "Local info settings:\n^2a                   ^71\n[4]\n"
    );
    console(&mut run, "localinfo * \"\"\n");
    assert_eq!(
        console(&mut run, "localinfo\n"),
        "Local info settings:\n[0]\n"
    );
    assert_eq!(
        console(&mut run, "serverinfo a\n"),
        "usage: serverinfo [ <key> <value> ]\n"
    );
    console(&mut run, "serverinfo hat two words\n");
    assert!(console(&mut run, "serverinfo\n").contains("two words\n"));
}

// spec FTEBI-39.8: the flags of `setfl` say who keeps the setting, and who is told of it
#[test]
fn a_setting_is_kept_and_told() {
    let mut run = game("");
    let is_saved = |run: &Running, name: &str| {
        let saved = run.world.server.builtins.engine().cvars.saved();
        saved.iter().any(|saved| saved == name)
    };
    let is_told = |run: &mut Running, line: &str| console(run, "serverinfo\n").contains(line);
    assert_eq!(console(&mut run, "setfl mine 5 u\n"), "");
    assert_eq!(console(&mut run, "mine\n"), "\"mine\" is \"5\"\n");
    assert!(!is_saved(&run, "mine"));
    assert!(!is_told(&mut run, "^2mine "));
    console(&mut run, "setfl mine 6 a\n");
    assert!(is_saved(&run, "mine"));
    assert!(!is_told(&mut run, "^2mine "));
    console(&mut run, "setfl mine 7 s\n");
    assert!(is_told(&mut run, "^2mine                ^77\n"));
    let sets = |run: &Running| run.world.server.builtins.engine().cvars.sets("mine");
    let before = sets(&run).unwrap();
    console(&mut run, "setfl mine 8 s\n");
    assert!(is_told(&mut run, "^2mine                ^78\n"));
    assert_eq!(sets(&run), Some(before + 1), "it is told of already");
    console(&mut run, "setfl mine 9 x\n");
    assert_eq!(console(&mut run, "mine\n"), "\"mine\" is \"8\"\n");
}

// spec FTEBI-39.8: another player's console has the commands for settings of its own
#[test]
fn another_players_console_has_ftes_commands() {
    let two = LoadOptions {
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let mut run = game_with("", &[], two);
    run.connect();
    let bytes = run.progs.clone();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let other = ClientId::new(1).unwrap();
    let mut does = |line: &str| {
        run.world.execute_console_as(&progs, other, line);
        printed(&mut run)
    };
    assert_eq!(does("set mine \"echo hi\""), "");
    assert_eq!(does("mine"), "\"mine\" is \"echo hi\"\n");
    assert_eq!(does("vstr mine"), "hi\n");
    assert_eq!(does("toggle"), "missing cvar name\n");
    assert_eq!(does("nonsense"), "Unknown command \"nonsense\"\n");
    does("toggle mine");
    assert_eq!(does("mine"), "\"mine\" is \"1\"\n");
    let host = run.world.server.builtins.engine().cvars.text("mine");
    assert_eq!(host, Some("echo hi"), "the host's stays as it was made");
}

// spec FTEBI-39.8: `serverinfoblob` gives a key a file's text, and `serverinfo *` keeps what is the
// engine's
#[test]
fn a_servers_info_has_a_file() {
    const LARGEST: usize = 64 * 1024 * 1024;
    for (size, out) in [(LARGEST, ""), (LARGEST + 1, "File is over 64mb\n")] {
        let text = vec![b'x'; size];
        let files = [("large", text.as_slice())];
        let options = LoadOptions {
            system: Some(Host::Given(Rc::new(MemorySystem::new(b"game", &files)))),
            ..LoadOptions::default()
        };
        let mut run = game_with("", &[], options);
        assert_eq!(console(&mut run, "serverinfoblob file large\n"), out);
        let listed = console(&mut run, "serverinfo\n");
        let line = format!("^2file                ^1<{size} BYTES>\n");
        assert_eq!(listed.contains(&line), out.is_empty(), "{listed}");
    }
    // A level of cheats has a key that is the engine's.
    let mut run = game_with("", &[("sv_cheats", "1")], LoadOptions::default());
    let before = console(&mut run, "serverinfo\n");
    assert!(before.contains("^2*"), "{before}");
    console(&mut run, "serverinfo hat red\n");
    assert_ne!(console(&mut run, "serverinfo\n"), before);
    let refused = console(&mut run, "serverinfo * x\n");
    assert_eq!(refused, "Can't set * keys\n");
    assert!(console(&mut run, "serverinfo\n").contains("^2hat "));
    assert_eq!(console(&mut run, "serverinfo * \"\"\n"), "");
    assert_eq!(console(&mut run, "serverinfo\n"), before);
}

// spec FTEBI-38.12: what a client of NetQuake's reads for the commands that FTE's server does in
// its own way
#[test]
fn a_client_reads_ftes_answers() {
    let two = LoadOptions {
        maxplayers: MaxPlayers::new(2),
        ..LoadOptions::default()
    };
    let mut run = game_with("", &[], two);
    let mut reads = |text: &str, line: &str| {
        let (sent, out) = says(&mut run, text);
        assert!(sent.contains(line), "{text}: {sent}");
        assert_eq!(out, "", "{text}");
    };
    reads("status", "players: 1 active (2 max)\n");
    reads("vote map other", "Voting is dissallowed on this server\n");
    reads("join", "You are not currently spectating.\n");
    reads("ping", "Client ping times:\n");
    reads("ping", " player\n");
    reads("tell player hi  there", "{player}: hi there\n");
    reads("tell nobody hi", "client does not exist\n");
    reads("tell player", "");
    let (sent, _) = says(&mut run, "ping");
    // id's server writes a ping four wide.
    let (before, _) = sent.split_once(" player\n").unwrap();
    let mut ping = before.chars().rev();
    let wide: Vec<char> = ping.by_ref().take(3).collect();
    assert!(wide.iter().all(|c| matches!(c, ' ' | '0'..='9')), "{sent}");
    assert_ne!(ping.next(), Some(' '), "{sent}");
    // Two numbers to a slot, and the second has nobody.
    let (sent, _) = says(&mut run, "pings");
    let (_, numbers) = sent.split_once("pingplreport ").unwrap();
    let (numbers, _) = numbers.split_once('\n').unwrap();
    let numbers: Vec<i32> = numbers.split(' ').map(|n| n.parse().unwrap()).collect();
    assert!(numbers[0] > 0, "{numbers:?}");
    assert_eq!(numbers[1..], [0, 0, 0]);
    run.connect();
    run.frames(1, TIC).unwrap();
    let second = ClientId::new(1).unwrap();
    run.world.client_command(second, "name other");
    run.frames(1, TIC).unwrap();
    heard(&mut run);
    for quiet in ["kick other", "ban other", "observe", "efpslist"] {
        let (sent, out) = says(&mut run, quiet);
        assert!(
            !sent.contains('\n') && out.is_empty(),
            "{quiet}: {sent}{out}"
        );
    }
    assert!(run.world.server.clients.is_active(second));
    let mut kept = |text: &str, line: &str| {
        says(&mut run, text);
        let (sent, _) = says(&mut run, "setinfo");
        assert!(sent.contains(line), "{text}: {sent}");
    };
    let mut voting = game_with("", &[("votelevel", "1")], LoadOptions::default());
    let (sent, _) = says(&mut voting, "vote map other");
    assert!(!sent.contains("dissallowed"), "{sent}");
    kept("playerexflags 1", "\tw_switch            0\n");
    kept("playerexflags 2", "\tw_switch            1\n");
    kept("playermodel zombie", "\tmodel               zombie\n");
    kept("playerskin 3", "\tskin                3\n");
    kept("name \"two words\"", "\tname                two words\n");
    says(&mut run, "playerexflags 3");
    assert!(!says(&mut run, "setinfo").0.contains("w_switch"));
}

/// What the first client of a QuakeWorld game under FTE reads after each of `commands`, and the world.
fn quakeworld_reads(
    rest: &str,
    settings: &[(&str, &str)],
    commands: &[&str],
) -> (World, Vec<String>) {
    let bytes = quake_world_progs_with("", rest);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        profile: GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap(),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 2, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\s\\spectator\\1");
    drop(world.take_messages(first()));
    world.server.console_out.clear();
    let read = commands.iter().map(|text| {
        world.client_command(first(), text);
        frames(&mut world, &progs, 2);
        let sent = world.take_messages(first()).packets.concat();
        String::from_utf8_lossy(&sent).into_owned()
    });
    let read = read.collect();
    (world, read)
}

// spec FTEBI-38.12: the same in a QuakeWorld game, whose server prints to the client and not by a
// redirect
#[test]
fn a_client_of_quakeworld_reads_ftes_answers() {
    let asked = [
        ("serverinfo", "^2maxclients"),
        ("setinfo", "User info settings:\n"),
        ("rate", "Effective rate is unlimited\n"),
        ("status", "name               userid frags\n"),
        ("sayone a hi there", "{a}: hi there\n"),
        ("sayone nobody hi", "client does not exist\n"),
        ("join", "Your game client doesn't support this command\n"),
        ("observe", "Your game client doesn't support this command\n"),
        ("god", "Cheats are not allowed on this server\n"),
    ];
    let (mut world, read) = quakeworld_reads("", &[], &asked.map(|(text, _)| text));
    for ((text, line), sent) in asked.iter().zip(&read) {
        assert!(sent.contains(line), "{text}: {sent}");
    }
    let out = core::mem::take(&mut world.server.console_out);
    assert_eq!(String::from_utf8_lossy(&out), "");
    let (world, read) = quakeworld_reads("", &[], &["efpslist", "nonsense"]);
    assert!(!read.concat().contains("nonsense"), "{read:?}");
    let out = String::from_utf8_lossy(&world.server.console_out).into_owned();
    assert_eq!(out, "Bad user command: nonsense\n");
}

// spec FTEBI-38.12: what a spectator says to one client, only spectators read while `sv_spectalk`
// is set
#[test]
fn a_spectator_says_something_to_one_client() {
    for (talks, reads) in [("0", true), ("1", false)] {
        let (mut world, _) = quakeworld_reads("", &[("sv_spectalk", talks)], &[]);
        let bytes = quake_world_progs_with("", "");
        let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
        world.client_command(second(), "sayone a hello");
        world.client_command(second(), "sayone s myself");
        frames(&mut world, &progs, 2);
        let mut sent = |id| {
            let packets = world.take_messages(id).packets.concat();
            String::from_utf8_lossy(&packets).into_owned()
        };
        let player = sent(first());
        assert_eq!(player.contains("[SPEC] {s}: hello\n"), reads, "{player}");
        let spectator = sent(second());
        assert!(spectator.contains("[SPEC] {s}: myself\n"), "{spectator}");
    }
}

// spec FTEBI-38.3: `UserCmd` is asked in a QuakeWorld game, but not about two words
// spec FTEBI-38.4: and `ChatMessage` is what a client says
// spec FTEBI-39.1: `clientcommand` is the client's in that game too
#[test]
fn a_program_of_quakeworld_is_asked() {
    let rest = "void(string s) dprint = #25;\nvoid(entity e, string s) clientcommand = #440;\n\
        float(string text) UserCmd = { dprint(\"asked \"); dprint(text); dprint(\"\\n\"); \
        if (text != \"mine\") return 0; clientcommand(self, \"rate\"); return 1; };\n\
        float(string text, float whom) ChatMessage = { dprint(text); dprint(\"\\n\"); return 1; };\n";
    let settings = [("developer", "1"), ("pr_imitatemvdsv", "-1")];
    let commands = ["mine", "yours", "admin", "say hello"];
    let (world, read) = quakeworld_reads(rest, &settings, &commands);
    assert!(
        read[0].contains("Effective rate is unlimited\n"),
        "{read:?}"
    );
    assert!(!read.concat().contains("hello"), "{read:?}");
    let out = String::from_utf8_lossy(&world.server.console_out).into_owned();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "asked mine",
            "asked yours",
            "Bad user command: yours",
            "Blocking potentially unsafe ktpro command: admin",
            "hello",
        ]
    );
}

/// What the server has sent back to `to`.
fn replies(world: &mut World, to: NetAdr) -> Vec<u8> {
    let packets = world.take_connectionless(to).into_iter();
    packets.flat_map(|(_, packet)| packet).collect()
}

// spec FTEBI-38.7: a packet that the server does not know goes to the program, with its sender
// spec FTEBI-38.8: a client that the program refuses reads why
// spec FTENET-6.1: a player on this computer has the loopback's link
#[test]
fn a_program_reads_packets_and_refuses_clients() {
    let rest = "void(string s) dprint = #25;\nfloat(string s) strlen = #114;\n\
        float(string s, string part) strstrofs = #221;\n\
        float(string from, string text) SV_ParseConnectionlessPacket = { \
        dprint(from); dprint(\" \"); dprint(text); if (self == world) dprint(\" nobody\"); \
        dprint(\"\\n\"); return text == \"mine\"; };\n\
        string(string from, string about, string features) SV_CheckRejectConnection = { \
        if (strstrofs(about, \"name\") == 1 && strlen(about) == 7) return \"Not you\"; return \"\"; };\n";
    let bytes = quake_world_progs_with("", rest);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let (mut world, _) = quakeworld_reads(rest, &[("developer", "1")], &[]);
    let ask = |world: &mut World, from: NetAdr, text: &[u8]| {
        world.send_connectionless(from, [&[0xff; 4], text].concat());
        world.frame(&progs, TIC).unwrap();
        let out = core::mem::take(&mut world.server.console_out);
        String::from_utf8_lossy(&out).into_owned()
    };
    let outside = NetAdr::new([10, 0, 0, 7], 27001);
    assert_eq!(
        ask(&mut world, outside, b"mine"),
        "10.0.0.7:27001 mine nobody\n"
    );
    assert_eq!(
        ask(&mut world, outside, b"yours"),
        "10.0.0.7:27001 yours nobody\n\
         bad connectionless packet from 10.0.0.7:27001:\nyours\n"
    );
    let slot = world.server.clients.get(first()).unwrap();
    let link = slot.quake_world().unwrap().connection.link().unwrap();
    assert!(link.netchan.can_packet(f64::MIN), "a link that never waits");
    let near = link.netchan.remote_address;
    assert_eq!(ask(&mut world, near, b"mine"), format!("{near} mine\n"));

    ask(&mut world, outside, b"getchallenge\n");
    let reply = replies(&mut world, outside);
    let challenge = String::from_utf8_lossy(&reply[5..]).into_owned();
    let text = format!("connect 28 7 {challenge} \"\\name\\b\"\n");
    let out = ask(&mut world, outside, text.as_bytes());
    assert_eq!(out, "* Game rejected a connection.\n");
    let reply = replies(&mut world, outside);
    assert!(reply.ends_with(b"n\nNot you"), "{reply:?}");
}
