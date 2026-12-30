// SPDX-License-Identifier: GPL-3.0-or-later

//! Menu programs: when each function is called, the keys, and the builtins that only a menu has.

#![expect(clippy::panic, reason = "test code: another drawing is a failed test")]

use std::collections::BTreeSet;
use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::system::{Host, MemorySystem};
use qc_edict::FittedProgram;
use qc_progs::Progs;
use qc_vm::{ErrorKind, RunError};

use super::{CRC_AT, calls_of_all, each, read};
use crate::fteqw::client_program::{
    Asked, ClientDevices, ClientFrame, Clipboard, ClothesColor, Connection, Cover, Devices,
    Drawing, Drawn, DrawnAs, DrawnEntity, Going, Hosting, Input, Lent, Letting, MenuProgram,
    MenuStart, Playback, Player, ProgramError, ScenePart, Screen, StartError, Toggle, Visibility,
};
use crate::fteqw::keys::KeyNumber;
use crate::world::tests::{compile_texts, sprite_file};

/// A menu's program has no order of its globals to keep, and only the fields that it declares.
const DEFS: &str = "#pragma target fte
float time, frametime;
entity self, world;
void end_sys_globals;
void end_sys_fields;
.string classname;
void(string s, ...) print = #4;
string(float f) ftos = #17;
float(string name) cvar = #14;
string(string s, ...) sprintf = #627;
";
/// `PROGHEADER_CRC_MENUQC`.
const CRC: i32 = 10020;

struct Spec<'a> {
    source: &'a str,
    crc: i32,
    frame: ClientFrame,
    settings: &'a [(&'a str, &'a str)],
    devices: ClientDevices,
    files: Vec<(&'static str, Vec<u8>)>,
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Self {
            source: "",
            crc: CRC,
            frame: ClientFrame {
                now: 10.0,
                frame_time: 0.05,
                screen: Screen {
                    size: [320.0, 240.0],
                    pixels: [640.0, 480.0],
                    ..Screen::default()
                },
                ..ClientFrame::default()
            },
            settings: &[],
            devices: ClientDevices::default(),
            files: Vec::new(),
        }
    }
}

struct Menu {
    bytes: Vec<u8>,
    program: MenuProgram,
    frame: ClientFrame,
    settings: Cvars,
}

fn fitted(compiled: &[u8]) -> Vec<u8> {
    let program = FittedProgram::for_menu(&read(compiled)).unwrap();
    program.bytes().to_vec()
}

impl Spec<'_> {
    fn try_start(self) -> Result<Menu, StartError> {
        let files = [("t.qc", format!("{DEFS}{}", self.source))];
        let (mut compiled, _) = compile_texts(&files, qc_sema::Dialect::Fteqcc);
        compiled[CRC_AT].copy_from_slice(&self.crc.to_le_bytes());
        let bytes = fitted(&compiled);
        let mut settings = Cvars::default();
        for (name, value) in self.settings {
            settings.create(name, "");
            settings.set(name, value);
        }
        let mut frame = self.frame;
        let files = self.files;
        let start = MenuStart {
            devices: self.devices,
            models: Rc::new(move |name| {
                let file = files.iter().find(|(known, _)| *known == name);
                file.map(|(_, bytes)| bytes.clone())
            }),
            system: Host::new(Rc::new(MemorySystem::new(b"id1", &[]))),
        };
        let mut lent = Lent {
            frame: &mut frame,
            settings: &mut settings,
        };
        let program = MenuProgram::start(&read(&bytes), start, &mut lent)?;
        Ok(Menu {
            bytes,
            program,
            frame,
            settings,
        })
    }

    fn start(self) -> Menu {
        self.try_start().unwrap()
    }
}

impl Menu {
    fn with<T>(
        &mut self,
        act: impl FnOnce(&mut MenuProgram, &Progs<'_>, &mut Lent<'_>) -> Result<T, RunError>,
    ) -> T {
        self.attempt(act).unwrap()
    }

    fn attempt<T>(
        &mut self,
        act: impl FnOnce(&mut MenuProgram, &Progs<'_>, &mut Lent<'_>) -> Result<T, RunError>,
    ) -> Result<T, RunError> {
        let progs = read(&self.bytes);
        let mut lent = Lent {
            frame: &mut self.frame,
            settings: &mut self.settings,
        };
        act(&mut self.program, &progs, &mut lent)
    }

    fn printed(&mut self) -> String {
        String::from_utf8(self.program.take_console()).unwrap()
    }

    fn draw(&mut self, shown: Drawn) -> String {
        self.with(|program, progs, lent| program.draw(progs, lent, shown));
        self.printed()
    }

    fn tell(&mut self, input: Input) -> bool {
        self.with(|program, progs, lent| program.tell(progs, lent, input))
    }

    fn key(&mut self, going: Going, key: KeyNumber, character: char) -> bool {
        self.tell(Input::Key {
            going,
            key,
            character: i32::try_from(u32::from(character)).unwrap(),
            device: 0,
        })
    }

    /// Runs the program's `GameCommand`, and what it prints.
    fn command(&mut self) -> String {
        self.printed();
        self.with(|program, progs, lent| program.game_command(progs, lent, b""));
        self.printed()
    }
}

/// A menu whose `GameCommand` does `body`, after the declarations `more`.
fn doing(more: &str, body: &str, spec: Spec<'_>) -> Menu {
    Spec {
        source: &format!("{more}\nvoid(string words) GameCommand = {{ {body} }};"),
        ..spec
    }
    .start()
}

fn said(more: &str, body: &str) -> String {
    doing(more, body, Spec::default()).command()
}

// spec CSM-30.1: the program knows the time before `m_init`, and no function of a client's runs
// spec CSM-30.10: `m_shutdown` is told of the end, but not when the program has failed
#[test]
fn a_menu_starts_and_ends() {
    let source = "void() m_init = { print(\"init \", ftos(time), \"\\n\"); };
        void(float before) init = { print(\"no\\n\"); };
        void() m_shutdown = { print(\"over\\n\"); };";
    let spec = || Spec {
        source,
        settings: &[("developer", "1")],
        ..Spec::default()
    };
    let mut menu = spec().start();
    assert_eq!(
        menu.printed(),
        "Initializing menu.dat\ninit 10\nInitialized menu.dat\n"
    );
    menu.frame.covers.insert(Cover::Menu);
    menu.with(|program, progs, lent| program.shut_down(progs, lent, None));
    assert_eq!(menu.printed(), "over\n");
    assert_eq!(menu.frame.covers, BTreeSet::new());

    let failed = RunError {
        kind: ErrorKind::Runaway,
        function: 1,
        statement: 1,
        trace: Vec::new(),
    };
    let mut menu = spec().start();
    menu.printed();
    menu.with(|program, progs, lent| program.shut_down(progs, lent, Some(&failed)));
    assert_eq!(menu.printed(), "");
}

// spec CSM-30.2: only a program with a menu's checksum starts, or one with the checksum of Wrath's
#[test]
fn only_a_menus_program_starts() {
    let start = |crc| {
        let spec = Spec {
            crc,
            ..Spec::default()
        };
        spec.try_start()
    };
    let refused = start(5927).err().unwrap();
    assert!(matches!(refused.error, ProgramError::NotMenu));
    assert_eq!(
        String::from_utf8(refused.printed).unwrap(),
        "progs crc is invalid for menu.dat\n"
    );
    let mut wrath = start(12776).ok().unwrap();
    assert_eq!(
        wrath.printed(),
        "progs crc is invalid for menu.dat\n(please correct .src include orders)\n"
    );
    let disabled = Spec {
        settings: &[("forceqmenu", "1")],
        ..Spec::default()
    };
    let disabled = disabled.try_start().err().unwrap();
    assert!(matches!(disabled.error, ProgramError::NoMenus));
}

// spec CSM-30.2: what a program printed before it failed is not lost
#[test]
fn a_menu_that_fails_to_start_says_what_it_printed() {
    let spec = Spec {
        source: "void(string s) error = #2; void() m_init = { print(\"so far\\n\"); error(\"no\"); };",
        ..Spec::default()
    };
    let failed = spec.try_start().err().unwrap();
    assert!(matches!(failed.error, ProgramError::Run(_)));
    assert!(failed.printed.starts_with(b"so far\n"));
}

// spec CSM-30.3: the menu is drawn with the size of the screen in units and in dots, a menu for
// DarkPlaces with the dots alone, and while a level loads only by a function for that
#[test]
fn a_menu_is_drawn_every_frame() {
    let ftes = Spec {
        source: "void(vector size, vector dots) m_draw = {
                print(sprintf(\"%v %v %g %g\\n\", size, dots, time, frametime)); };
            void(vector size, float alone) m_drawloading = {
                print(sprintf(\"loading %v %g\\n\", size, alone)); };",
        ..Spec::default()
    };
    let mut menu = ftes.start();
    menu.frame.now = 11.0;
    assert_eq!(menu.draw(Drawn::Game), "320 240 0 640 480 0 11 0.05\n");
    assert_eq!(menu.draw(Drawn::Loading), "loading 320 240 0 0\n");
    assert_eq!(menu.draw(Drawn::LoadingAlone), "loading 320 240 0 1\n");

    let darkplaces = Spec {
        source: "void(float width, float height) m_draw = {
                print(sprintf(\"%g %g\\n\", width, height)); };",
        ..Spec::default()
    };
    let mut menu = darkplaces.start();
    assert_eq!(menu.draw(Drawn::Game), "640 480\n");
    assert_eq!(menu.draw(Drawn::Loading), "");
}

// spec CSM-30.3: a function that sleeps goes on when the menu is drawn at a later time
#[test]
fn a_sleeping_function_goes_on() {
    let more = "void(float seconds) sleep = #212;";
    let mut menu = doing(more, "sleep(2); print(\"awake\\n\");", Spec::default());
    assert_eq!(menu.command(), "");
    menu.frame.now = 11.0;
    assert_eq!(menu.draw(Drawn::Game), "");
    menu.frame.now = 12.5;
    assert_eq!(menu.draw(Drawn::Game), "awake\n");
}

// spec CSM-30.4: the mouse is told of in the units of the screen, with the number of the device
#[test]
fn a_menu_is_told_of_the_mouse() {
    let mut menu = Spec {
        source: "float(float kind, float a, float b, float device) Menu_InputEvent = {
            print(sprintf(\"%g %g %g %g\\n\", kind, a, b, device)); return a > 10; };",
        ..Spec::default()
    }
    .start();
    assert!(!menu.tell(Input::MouseMoved {
        by: [6.0, 8.0],
        device: 2,
    }));
    assert!(menu.tell(Input::MouseAt {
        place: [60.0, 80.0],
        device: 0,
    }));
    assert!(!menu.tell(Input::Stick {
        axis: 3,
        value: 0.5,
        device: 1,
    }));
    assert!(!menu.tell(Input::Accelerated([1.0; 3])));
    assert_eq!(menu.printed(), "2 3 4 2\n3 30 40 0\n6 3 0.5 1\n");
}

// spec CSM-30.5: a key that goes up is told only when it went down here, and a touch that the
// program does not take is the mouse's button
#[test]
fn a_menu_is_told_of_keys() {
    let mut menu = Spec {
        source: "float(float kind, float key, float character, float device) Menu_InputEvent = {
            print(sprintf(\"%g %g %g\\n\", kind, key, character)); return key == 97; };",
        ..Spec::default()
    }
    .start();
    let a = KeyNumber::new(97);
    assert!(!menu.key(Going::Up, a, 'a'));
    assert!(menu.key(Going::Down, a, 'a'));
    assert!(menu.key(Going::Up, a, 'a'));
    assert!(!menu.key(Going::Up, a, 'a'));
    assert_eq!(menu.printed(), "0 97 97\n1 97 97\n");

    assert!(!menu.key(Going::Down, KeyNumber::TOUCH, '\0'));
    let of = |key: KeyNumber| key.for_program();
    assert_eq!(
        menu.printed(),
        format!(
            "0 {} 0\n0 {} 0\n",
            of(KeyNumber::TOUCH),
            of(KeyNumber::MOUSE)
        )
    );
}

// spec CSM-30.5: without `Menu_InputEvent` the two older functions are told, and a key that goes
// down is always the menu's
#[test]
fn an_older_menu_is_told_of_keys() {
    let mut menu = Spec {
        source: "void(float key, float character) m_keydown = {
                print(sprintf(\"down %g %g\\n\", key, character)); };
            void(float key, float character) m_keyup = {
                print(sprintf(\"up %g %g\\n\", key, character)); };",
        ..Spec::default()
    }
    .start();
    assert!(menu.key(Going::Down, KeyNumber::ESCAPE, '\0'));
    assert!(!menu.key(Going::Up, KeyNumber::ESCAPE, '\0'));
    assert!(menu.key(Going::Down, KeyNumber::TOUCH, '\0'));
    let mouse = KeyNumber::MOUSE.for_program();
    assert_eq!(
        menu.printed(),
        format!("down 27 0\nup 27 0\ndown {mouse} 0\n")
    );
    let mut none = Spec::default().start();
    assert!(!none.key(Going::Down, KeyNumber::ESCAPE, '\0'));
}

/// A menu that opens and closes as it is told to.
const TOGGLED: &str = "void(float to) setkeydest = #601; float() getkeydest = #602;
    void(float mode) m_toggle = {
        print(sprintf(\"toggle %g at %g\\n\", mode, getkeydest())); setkeydest(mode ? 2 : 0); };";

// spec CSM-30.6: a menu is told to close only when it is open
// spec CSM-31.9: `setkeydest` opens the menu over the console, and closes it
#[test]
fn a_menu_opens_and_closes() {
    let mut menu = Spec {
        source: TOGGLED,
        ..Spec::default()
    }
    .start();
    let toggle = |menu: &mut Menu, toggle| {
        menu.with(|program, progs, lent| program.toggle(progs, lent, toggle))
    };
    assert!(!toggle(&mut menu, Toggle::Close));
    menu.frame.covers = [Cover::Message, Cover::Console].into();
    assert!(toggle(&mut menu, Toggle::Open));
    assert_eq!(menu.frame.covers, [Cover::Menu].into());
    // A console that opens over the menu stays there.
    menu.frame.covers.insert(Cover::Console);
    assert!(toggle(&mut menu, Toggle::Open));
    assert_eq!(menu.frame.covers, [Cover::Menu, Cover::Console].into());
    assert!(toggle(&mut menu, Toggle::Close));
    assert_eq!(menu.frame.covers, [Cover::Console].into());
    assert_eq!(
        menu.printed(),
        "toggle 1 at 0\ntoggle 1 at 2\ntoggle 0 at 2\n"
    );
}

// spec CSM-30.6: a menu that takes the keys again when it must let go of them is ended
#[test]
fn a_menu_must_let_go_of_the_keys() {
    let release = |source: &str| {
        let mut menu = Spec {
            source,
            ..Spec::default()
        }
        .start();
        menu.with(|program, progs, lent| program.toggle(progs, lent, Toggle::Open));
        let letting = menu.with(|program, progs, lent| program.release(progs, lent));
        (
            letting,
            menu.frame.covers.contains(&Cover::Menu),
            menu.printed(),
        )
    };
    let (letting, is_open, _) = release(TOGGLED);
    assert_eq!((letting, is_open), (Letting::Gone, false));
    let (letting, _, printed) = release(&TOGGLED.replace("mode ? 2 : 0", "2"));
    assert_eq!(letting, Letting::Kept);
    assert!(
        printed.ends_with("^&C0Menuqc retook key grabs when ordered to yield. Killing.\n"),
        "{printed}"
    );
}

// spec CSM-30.7: the console asks the program about its lines
// spec CSM-30.8: the program says which part of the server list a server belongs to
// spec CSM-30.9: the program is told when its textures are gone
#[test]
fn a_menu_is_asked_other_things() {
    let mut menu = Spec {
        source: "float(string line) m_consolecommand = { print(line, \"\\n\"); return line == \"a b\"; };
            float(float place) m_gethostcachecategory = { return place + 5.5; };
            void(string by) Menu_RendererRestarted = { print(\"again \", by, \"\\n\"); };
            void(string words) GameCommand = { print(\"game \", words, \"\\n\"); };
            void(string name, optional string about) registercommand = #352;
            void() m_init = { registercommand(\"mine\", \"What it does\"); registercommand(\"echo\"); };",
        ..Spec::default()
    }
    .start();
    assert_eq!(menu.program.commands(), [b"mine".to_vec()]);
    let run = |menu: &mut Menu, line: &[u8]| {
        menu.with(|program, progs, lent| program.run_command(progs, lent, line))
    };
    assert!(run(&mut menu, b"a b"));
    assert!(!run(&mut menu, b"c"));
    menu.with(|program, progs, lent| program.game_command(progs, lent, b"x y"));
    menu.with(|program, progs, lent| program.renderer_restarted(progs, lent, b"test"));
    assert_eq!(menu.printed(), "a b\nc\ngame x y\nagain test\n");
    let category = menu.with(|program, progs, lent| program.server_category(progs, lent, -1));
    assert_eq!(category, 4);
    let none = Spec::default()
        .start()
        .with(|program, progs, lent| program.server_category(progs, lent, 7));
    assert_eq!(none, 0);
}

// spec CSM-31.1: the settings of the size of the screen are the size that it has now
#[test]
fn the_size_of_the_screen_is_a_setting() {
    assert_eq!(
        said(
            "",
            "print(sprintf(\"%g %g %g %g %g\", cvar(\"vid_conwidth\"), cvar(\"vid_conheight\"),
                cvar(\"vid_pixwidth\"), cvar(\"vid_pixheight\"), cvar(\"VID_conwidth\")));"
        ),
        "320 240 640 480 0"
    );
}

// spec CSM-31.2: DarkPlaces' names of settings are FTE's, for each of the three builtins
#[test]
fn darkplaces_settings_are_ftes() {
    let mut menu = doing(
        "string(string name) cvar_string = #71; void(string name, string value) cvar_set = #15;",
        "print(cvar_string(\"_cl_name\")); cvar_set(\"_cl_name\", \"7\");
            print(ftos(cvar(\"_cl_name\")), cvar_string(\"name\"));",
        Spec {
            settings: &[("name", "ann")],
            ..Spec::default()
        },
    );
    assert_eq!(menu.command(), "ann77");
}

const CHAINS: &str = "entity() spawn = #22; void(entity e) remove = #23;
    .entity chain; .float bits; entity a, b, c;
    entity(.string field, string text) findchain = #26;
    entity(.float field, float number) findchainfloat = #27;
    entity(.float field, float flags) findchainflags = #88;
    void(entity e) show = { while (e) { print(e.classname); e = e.chain; } print(\"|\"); };
    void() make = {
        a = spawn(); a.classname = \"a\"; a.bits = 1;
        b = spawn(); b.classname = \"b\"; b.bits = 2;
        c = spawn(); c.classname = \"c\"; c.bits = 3; };";

// spec CSM-31.3: the chains of the entities with a text, with a number and without some flags
#[test]
fn a_menu_chains_its_entities() {
    let body = "make(); b.classname = \"a\"; show(findchain(classname, \"a\"));
        b.classname = \"b\"; show(findchainfloat(bits, 3)); show(findchainflags(bits, 1));
        show(findchainflags(bits, 4)); show(findchain(classname, \"z\"));";
    assert_eq!(said(CHAINS, body), "aa|c|b|cba||");
}

// spec CSM-31.5: a removed entity keeps its fields, and a copy has those of the other
#[test]
fn a_menu_removes_and_copies() {
    let more = format!(
        "{CHAINS} void(entity from, entity to) copyentity = #47;
        float(entity e) wasfreed = #353; float(entity e) etof = #79; entity(float n) ftoe = #80;"
    );
    let body = "make(); copyentity(c, a); print(a.classname, ftos(a.bits));
        remove(b); print(b.classname, ftos(wasfreed(b)), ftos(wasfreed(a)));
        print(ftos(ftoe(etof(c)) == c), ftos(etof(ftoe(9999))));";
    assert_eq!(said(&more, body), "c3b1010");
}

// spec CSM-31.6: `objerror` says so and removes the entity, unless the player is a developer
#[test]
fn objerror_goes_on() {
    let more =
        format!("{CHAINS} void(string s, ...) objerror = #3; float(entity e) wasfreed = #353;");
    let body = "make(); self = a; objerror(\"bad \", \"thing\"); print(\"on \", ftos(wasfreed(a)), \"\\n\");";
    let printed = said(&more, body);
    assert!(
        printed.ends_with("======OBJECT ERROR======\nbad thing\non 1\n"),
        "{printed}"
    );
    let spec = Spec {
        settings: &[("developer", "1")],
        ..Spec::default()
    };
    let printed = doing(&more, body, spec).command();
    assert!(printed.contains("======OBJECT ERROR======\nbad thing\n"));
    assert!(printed.ends_with("on 0\n"), "{printed}");
}

// spec CSM-31.7: `stackdump` prints the functions that run, the innermost first with its values
// spec CSM-31.8: `crash` ends the program with its own name
#[test]
fn a_menu_shows_its_functions() {
    let more = "void() stackdump = #73; void(float depth) inner = { stackdump(); };";
    let printed = said(more, "inner(7);");
    let inner = printed.find(" : inner+").unwrap();
    let outer = printed.find(" : GameCommand+").unwrap();
    let depth = printed.find("depth").unwrap();
    assert!(inner < depth && depth < outer, "{printed}");

    let source = "void() crash = #72; void() m_init = { crash(); };";
    let failed = Spec {
        source,
        ..Spec::default()
    };
    let failed = failed.try_start().err().unwrap();
    assert!(failed.to_string().contains("crash called"), "{failed}");
}

// spec CSM-31.9: `setkeydest` knows two places
#[test]
fn keys_go_to_the_game_or_the_menu() {
    let failed = Spec {
        source: "void(float to) setkeydest = #601; void() m_init = { setkeydest(1); };",
        ..Spec::default()
    };
    let failed = failed.try_start().err().unwrap().to_string();
    assert!(
        failed.contains("PF_setkeydest: wrong destination 1 !"),
        "{failed}"
    );
}

// spec CSM-31.15: what the program may know of the client and of the server
#[test]
fn a_menu_knows_the_state_of_the_client() {
    let state = |hosting, connection, playback| {
        let mut spec = Spec::default();
        spec.frame.hosting = hosting;
        spec.frame.connection = connection;
        spec.frame.playback = playback;
        spec.frame.players = vec![Player::default(); 4];
        doing(
            "float() isserver = #60; float() clientcount = #61; float() clientstate = #62;
                float() isdemo = #349;",
            "print(sprintf(\"%g %g %g %g\", isserver(), clientcount(), clientstate(), isdemo()));",
            spec,
        )
        .command()
    };
    let live = Playback::Live;
    assert_eq!(state(Hosting::Elsewhere, Connection::None, live), "0 0 1 0");
    assert_eq!(
        state(Hosting::Elsewhere, Connection::Connecting, Playback::Demo),
        "0 0 2 1"
    );
    assert_eq!(state(Hosting::Alone, Connection::Active, live), "0.5 1 2 0");
    assert_eq!(state(Hosting::Shared, Connection::None, live), "1 4 2 0");
}

// spec CSM-31.16: texts for the players and another level need a server that runs here
#[test]
fn a_menu_reaches_its_own_server() {
    let done = |hosting, connection| {
        let mut spec = Spec::default();
        spec.frame.hosting = hosting;
        spec.frame.connection = connection;
        spec.frame.players = vec![Player::default(); 4];
        let mut menu = doing(
            "void(string s, ...) bprint = #5; void(float to, string s, ...) msprint = #6;
                void(string s, ...) cprint = #7; void(string map) changelevel = #64;",
            "bprint(\"to \", \"all\"); msprint(3, \"to \", \"one\"); msprint(4, \"none\");
                msprint(-1, \"none\"); cprint(\"in the \", \"middle\"); changelevel(\"e1m1\");",
            spec,
        );
        menu.command();
        let commands = menu.program.take_commands();
        let asked = menu.program.take_asked();
        assert_eq!(asked.centre, [(0, b"in the middle".to_vec())]);
        (asked.to_players, commands)
    };
    let level = b"changelevel \"e1m1\"\n".to_vec();
    let (to_players, commands) = done(Hosting::Shared, Connection::Active);
    assert_eq!(
        to_players,
        [(None, b"to all".to_vec()), (Some(3), b"to one".to_vec())]
    );
    assert_eq!(commands, level);
    let (to_players, commands) = done(Hosting::Elsewhere, Connection::None);
    assert_eq!((to_players, commands), (Vec::new(), level));
    let (_, commands) = done(Hosting::Elsewhere, Connection::Active);
    assert_eq!(commands, b"");
}

struct Copied(&'static [u8]);

impl Devices for Copied {
    fn copied_text(&self, clipboard: Clipboard) -> Option<Vec<u8>> {
        (clipboard == Clipboard::Copied).then(|| self.0.to_vec())
    }
}

// spec CSM-31.10: each character that was copied is an event of its own
#[test]
fn pasted_text_is_told_by_characters() {
    let menu = |kind| {
        let spec = Spec {
            devices: ClientDevices::new(Rc::new(Copied("a\u{e9}\u{20ac}".as_bytes()))),
            ..Spec::default()
        };
        doing(
            "void(float kind) clipboard_get = #0;
                float(float kind, float key, float character, float device) Menu_InputEvent = {
                print(sprintf(\"%g %g %g,\", kind, key, character)); return 0; };",
            &format!("clipboard_get({kind});"),
            spec,
        )
        .command()
    };
    assert_eq!(menu(0), "8 0 97,8 0 233,8 0 8364,");
    assert_eq!(menu(1), "");
}

// spec CSM-31.17: a sound to load gives its name, and one without a name gives none
#[test]
fn a_menu_loads_sounds() {
    let mut menu = doing(
        "string(string name) precache_sound = #29; float(string s) validstring = #81;",
        "print(precache_sound(\"misc/menu1.wav\"), ftos(validstring(precache_sound(\"\"))));",
        Spec::default(),
    );
    assert_eq!(menu.command(), "misc/menu1.wav0");
    let sounds = menu.program.take_asked().sounds;
    assert_eq!(sounds, [b"misc/menu1.wav".to_vec()]);
}

const SCENE: &str = "entity() spawn = #22; void(entity e) remove = #23;
    void(string name) precache_model = #91; void(entity e, string name) setmodel = #90;
    void(entity e, vector at) setorigin = #92; float(string name) getmodelindex = #200;
    void() clearscene = #300; void(entity e) addentity = #302; void() renderscene = #304;
    void(entity e, vector dir, vector average, vector range) addentity_lighting = #0;
    void(entity e, string name, string text) setcustomskin = #376;
    float(float number, ...) setproperty = #303; vector(float number) getproperty = #309;
    .string model; .vector origin, angles, mins, maxs, colormod;
    .float modelindex, skin, frame, frame2, lerpfrac, frame1time, frame2time, alpha, renderflags,
        colormap, skinobject, drawmask;
    entity e;";

fn with_sprite() -> Spec<'static> {
    Spec {
        files: vec![("a.spr", sprite_file(16, 8))],
        ..Spec::default()
    }
}

/// What a menu asks for that draws `body` between `clearscene` and `renderscene`.
fn scene(body: &str) -> (Asked, String) {
    let body = format!("e = spawn(); clearscene(); {body} renderscene();");
    let mut menu = doing(SCENE, &body, with_sprite());
    let printed = menu.command();
    (menu.program.take_asked(), printed)
}

fn only_entity(asked: &Asked) -> DrawnEntity {
    let [Drawing::Scene(scene)] = &*asked.drawings else {
        panic!("{:?}", asked.drawings);
    };
    let [ScenePart::Own(drawn)] = &*scene.parts else {
        panic!("{:?}", scene.parts);
    };
    (**drawn).clone()
}

// spec CSM-31.11: a model gets a number when it is first named, and an entity its name and size
#[test]
fn a_menus_models_are_numbered_as_they_are_named() {
    let body =
        "precache_model(\"a.spr\"); e = spawn(); setmodel(e, \"b.mdl\"); setorigin(e, '1 2 3');
        print(sprintf(\"%g %g %s %v %v\", getmodelindex(\"\"),
            e.modelindex == getmodelindex(\"b.mdl\") && e.modelindex != getmodelindex(\"a.spr\"),
            e.model, e.mins, e.origin));";
    let mut menu = doing(SCENE, body, with_sprite());
    assert_eq!(
        menu.command(),
        "^&C0Unable to load b.mdl\n0 1 b.mdl -16 -16 -16 1 2 3"
    );
}

// spec CSM-31.13: a menu's scene has no map, no status bar and nobody's view
#[test]
fn a_menus_scene_is_empty() {
    let (asked, printed) =
        scene("print(sprintf(\"%g %v\", setproperty(202, 3), getproperty(202)));");
    let [Drawing::Scene(scene)] = &*asked.drawings else {
        panic!("{:?}", asked.drawings);
    };
    assert_eq!(scene.view.world, Visibility::Hidden);
    assert_eq!(scene.view.status_bar, Visibility::Hidden);
    assert_eq!(scene.parts, []);
    assert_eq!(scene.view.area.size, [320.0, 240.0]);
    assert_eq!(printed, "1 0 0 0");
}

// spec CSM-31.14: the entity's own fields say how it is drawn, by the name of its model
#[test]
fn a_menus_entity_is_drawn_by_its_fields() {
    let (asked, _) = scene(
        "e.model = \"a.spr\"; e.origin = '1 2 3'; e.angles = '0 90 0'; e.skin = 2; e.frame = 4;
            e.frame2 = 5; e.lerpfrac = 0.25; e.frame1time = 6; e.frame2time = 7; e.alpha = 0.5;
            e.colormod = '1 0 0'; e.renderflags = 4 | 2 | 1; e.colormap = 1024 + 16 * 4 + 13;
            addentity(e);",
    );
    let drawn = only_entity(&asked);
    assert_eq!(drawn.model_name, "a.spr");
    assert_eq!(drawn.origin.get(), [1.0, 2.0, 3.0]);
    let [forward, ..] = drawn.axes;
    assert!(forward.y() > 0.99);
    assert_eq!(drawn.skin, 2);
    // Of the flags, only two mean something in a menu.
    assert_eq!(drawn.drawn_as, DrawnAs::NEAR);
    assert_eq!(drawn.shirt, ClothesColor::Row(4));
    assert_eq!(drawn.trousers, ClothesColor::Row(13));
    assert_eq!(drawn.tint.unwrap().get(), [1.0, 0.0, 0.0]);
    let [first, second, ..] = drawn.shown.state().regular.blends;
    assert_eq!((first.animation, second.animation), (4, 5));
    assert!((first.weight - 0.75).abs() < 0.001 && (second.weight - 0.25).abs() < 0.001);
    assert!((first.time - 6.0).abs() < 0.001 && (second.time - 7.0).abs() < 0.001);
    assert!((drawn.alpha - 0.5).abs() < 0.001);

    let (asked, _) = scene("e.model = \"a.spr\"; e.colormap = 3; addentity(e);");
    let plain = only_entity(&asked);
    assert_eq!(plain.player, None);
    assert_eq!(plain.shirt, ClothesColor::Row(1));
    assert_eq!(plain.trousers, ClothesColor::Row(6));
    assert_eq!(plain.tint, None);
    assert!((plain.alpha - 1.0).abs() < 0.001);
}

// spec CSM-31.14: the light may be given, and the world and a removed entity are not drawn
#[test]
fn a_menu_may_light_an_entity() {
    let (asked, _) =
        scene("e.model = \"a.spr\"; addentity_lighting(e, '0 0 1', '1 2 3', '4 5 6');");
    let lighting = only_entity(&asked).lighting.unwrap();
    assert_eq!(lighting.direction.get(), [0.0, 0.0, 1.0]);
    assert_eq!(lighting.average.get(), [1.0, 2.0, 3.0]);
    assert_eq!(lighting.range.get(), [4.0, 5.0, 6.0]);
    let (_, printed) = scene("addentity(world); remove(e); addentity(e); addentity(spawn());");
    let line = "Tried drawing a free/removed/world entity\n";
    assert_eq!(printed.matches(line).count(), 2, "{printed}");
}

// spec CSM-31.12: a skin of a text or of a file is shown, until the entity has another or none
#[test]
fn a_menus_entity_has_its_own_skin() {
    let skinned = |body: &str| {
        let mut spec = with_sprite();
        spec.files.push(("a.skin", b"head,blue".to_vec()));
        let body = format!(
            "e = spawn(); clearscene(); e.model = \"a.spr\"; {body} addentity(e);
            renderscene();"
        );
        let mut menu = doing(SCENE, &body, spec);
        let printed = menu.command();
        let skin = only_entity(&menu.program.take_asked()).custom_skin;
        let shader = skin.map(|skin| skin.parts.first().unwrap().shader.clone());
        (shader, printed)
    };
    let set = "setcustomskin(e, \"\", \"head,red\");";
    let show = "print(ftos(e.skinobject));";
    let red = Some(b"red".to_vec());
    assert_eq!(skinned(&format!("{set}{show}")), (red, "1".to_owned()));
    let from_file = "setcustomskin(e, \"a.skin\", \"\");";
    assert_eq!(
        skinned(&format!("{from_file}{show}")),
        (Some(b"blue".to_vec()), "-1".to_owned())
    );
    let away = "setcustomskin(e, \"\", \"\");";
    assert_eq!(
        skinned(&format!("{set}{away}{show}")),
        (None, "0".to_owned())
    );
    // The number of a skin that is gone is free again.
    assert_eq!(skinned(&format!("{set}{away}{from_file}{show}")).1, "-1");
}

// spec CSM-31.18: every builtin that FTEQW has for a menu's program has an answer here
#[test]
fn every_builtin_of_a_menu_is_answered() {
    let programs = calls_of_all(ProgramKind::Menu, DEFS);
    for (source, name) in each(&programs) {
        let mut menu = Spec {
            source,
            ..Spec::default()
        }
        .start();
        let done = menu.attempt(|program, progs, lent| {
            program.game_command(progs, lent, format!("t_{name}").as_bytes())
        });
        let error = done.err().map(|error| error.to_string());
        let error = error.unwrap_or_default();
        assert!(!error.contains("not implemented"), "{name}: {error}");
    }
}
