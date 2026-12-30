// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The keys, the mouse, the computer, the servers and the videos, as a program has them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use qs_units::Vec3;

use super::super::{
    Asked, ClientDevices, Clipboard, Controller, ControllerEffect, Cover, Cursor, Devices, Drawing,
    GameDir, GameDirPlace, Hosting, MouseUse, Playback, Video, VideoState,
};
use super::{Client, Spec};
use crate::fteqw::keys::{BindSlot, KeyNumber};

const BUILTINS: &str = "
vector() getmousepos = #344;
void(float usecursor, optional string cursorimage, optional vector hotspot, optional float scale) setcursormode = #343;
float(float effective) getcursormode = #0;
void(vector newpos) setmousepos = #0;
void(float trg) setmousetarget = #603;
float() getmousetarget = #604;
string(string command, optional float bindmap) findkeysforcommand = #610;
string(string command, optional float bindmap) findkeysforcommandex = #0;
string(float key, optional float bindmap, optional float modifier) getkeybind = #342;
float(float key, string bind, optional float bindmap, optional float modifier) setkeybind = #0;
vector() getbindmaps = #631;
float(vector bm) setbindmaps = #632;
float(string keyname) stringtokeynum = #341;
string(float keynum) keynumtostring = #340;
void(float device) controller_query = #740;
void(float device, float lowmult, float highmult, float duration) controller_rumble = #741;
void(float device, float left, float right, float duration) controller_rumbletriggers = #0;
float(float device) gp_getlayout = #0;
void(float device, vector color) gp_setledcolor = #0;
void(float device, void *data, int size) gp_settriggerfx = #0;
void(string newcaption) setwindowcaption = #0;
float() isdemo = #349;
float() isserver = #350;
vector(float mode, optional float forfullscreen) getresolution = #608;
void(string sourceshader, string replacement, float offset) remapshader = #0;
void(float type, string text) clipboard_set = #0;
string(float seat, string key) getlocaluserinfo = #0;
int(float seat, string key, void *buf, int size) getlocaluserinfoblob = #0;
void(float seat, string key, string value) setlocaluserinfo = #0;
void(float seat, string key, void *buf, int size) setlocaluserinfoblob = #0;
string(float n, float prop) getgamedirinfo = #626;
string(int n, int prop) getpackagemanagerinfo = #0;
float(string address, string content) sendpacket = #0;
float(float type) gethostcachevalue = #611;
string(float fld, float hostnr) gethostcachestring = #612;
float(float fld, float hostnr) gethostcachenumber = #621;
float(string key) gethostcacheindexforkey = #622;
void(string key) addwantedhostcachekey = #623;
string() getextresponse = #624;
void() resethostcachemasks = #615;
void(float mask, float fld, string str, float op) sethostcachemaskstring = #616;
void(float mask, float fld, float num, float op) sethostcachemasknumber = #617;
void() resorthostcache = #618;
void(float fld, float descending) sethostcachesort = #619;
void(optional float dopurge) refreshhostcache = #620;
float(string file, optional string id) cin_open = #0;
void(string file) cin_close = #0;
void(string file, float newstate) cin_setstate = #0;
float(...) cin_getstate = #0;
void(string file) cin_restart = #0;
void(string name, string uri) gecko_navigate = #0;
float(string name, float key, float eventtype, optional float charcode) gecko_keyevent = #0;
void(string name, float x, float y) gecko_mousemove = #0;
void(string name, float w, float h) gecko_resize = #0;
vector(string name) gecko_get_texture_extent = #0;
string(string name, string prop) gecko_getproperty = #0;
void*(int size) memalloc = #0;
";

/// A client whose `GameCommand` does `body`, once its keys have their commands.
fn started(body: &str, spec: Spec<'_>, binds: &[&str]) -> Client {
    let mut client = Spec {
        source: &format!(
            "{BUILTINS}{}void(string s) GameCommand = {{ {body} }};",
            spec.source
        ),
        ..spec
    }
    .start();
    for line in binds {
        client.frame.keys.bind(line.as_bytes(), |_| None);
    }
    client
}

fn said(body: &str, binds: &[&str]) -> String {
    started(body, Spec::default(), binds).command()
}

fn asked(body: &str) -> Asked {
    let mut client = started(body, Spec::default(), &[]);
    client.command();
    client.program.take_asked()
}

// spec CSM-24.1: the numbers of the first 16 keys are each in quotes, and there are always two
// spec CSM-24.1: `findkeysforcommandex` names every key with what is held
#[test]
fn a_program_finds_the_keys_of_a_command() {
    let binds = [
        "bind UPARROW +forward",
        "bind ctrl+w +forward",
        "in_bind 2 a +back",
    ];
    let body = "print(findkeysforcommand(\"+forward\"), \"|\", findkeysforcommand(\"kill\"));
        print(\"|\", findkeysforcommand(\"+back\", 2), \"|\", findkeysforcommandex(\"+forward\"));
        print(\"|\", findkeysforcommandex(\"+back\", 2), \"|\", findkeysforcommandex(\"kill\"));";
    assert_eq!(
        said(body, &binds),
        " '119' '128'| '-1' '-1'| '97' '-1'|Ctrl+w UPARROW|a|"
    );
    let many: Vec<String> = ('a'..='z').map(|key| format!("bind {key} go")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let numbers = said("print(findkeysforcommand(\"go\"));", &many);
    assert_eq!(numbers.split_whitespace().count(), 16);
    let names = said("print(findkeysforcommandex(\"go\"));", &many);
    assert_eq!(names.split(' ').count(), 26);
}

// spec CSM-24.2: a program reads and changes the commands of the keys
#[test]
fn a_program_changes_a_command() {
    let body = "print(getkeybind(120), \"|\", getkeybind(120, 0, 4), \"|\", getkeybind(120, 3));
        if (getkeybind(121) == __NULL__) print(\"|none\");
        setkeybind(120, \"wave\", 0, 1);
        setkeybind(121, \"duck\");
        setkeybind(122, \"roll\", 1);
        setkeybind(122, \"lost\", 0, 99);
        print(\"|\", getkeybind(120, 0, 1), \"|\", getkeybind(121, 0, 7));
        print(\"|\", ftos(setbindmaps('3 1')), \"|\", vtos(getbindmaps()));
        print(\"|\", getkeybind(120, -1), \"|\", getkeybind(122, -1));";
    let binds = ["bind x jump", "bind ctrl+x kill", "in_bind 3 x fly"];
    let mut client = started(body, Spec::default(), &binds);
    assert_eq!(
        client.command(),
        "jump|kill|fly|none|wave|duck|1|'3 1 0'|fly|roll"
            .replace("'3 1 0'", "'3.000000 1.000000 0.000000'")
    );
    // The client has what its program changed.
    let keys = &client.frame.keys;
    let duck = keys.command(KeyNumber::new(121), BindSlot::default());
    assert_eq!(duck, Some(&b"duck"[..]));
    assert_eq!(keys.command(KeyNumber::new(122), BindSlot::default()), None);
}

// spec CSM-24.3: a key's name and number, and -1 for a name with something held
#[test]
fn a_program_names_a_key() {
    let body = "print(ftos(stringtokeynum(\"MOUSE1\")), \" \", ftos(stringtokeynum(\"A\")));
        print(\" \", ftos(stringtokeynum(\"ctrl+a\")), \" \", ftos(stringtokeynum(\"nokey\")));
        print(\" \", keynumtostring(512), \" \", keynumtostring(97), \" \", keynumtostring(-1));";
    assert_eq!(said(body, &[]), "512 97 -1 -1 MOUSE1 a <KEY NOT FOUND>");
}

// spec CSM-24.4: the mouse tells how far it moved, once, until the program asks for its place
#[test]
fn a_program_has_the_mouse() {
    let of = |body: &str| {
        let mut spec = Spec::default();
        spec.frame.mouse.place = [30.0, 40.0];
        spec.frame.mouse.moved = [3.0, -4.0];
        let mut client = started(body, spec, &[]);
        (client.command(), client.program.take_asked())
    };
    let show = "print(sprintf(\"%v,\", getmousepos()));";
    let (text, asked) = of(&format!("setmousepos('1 2'); {show} {show}"));
    assert_eq!(text, "3 -4 0,0 0 0,");
    assert_eq!(asked.mouse_to, None);
    let (text, asked) = of(&format!(
        "setmousetarget(2); setmousepos('1 2'); {show} setmousetarget(1); {show}"
    ));
    assert_eq!(text, "30 40 0,0 0 0,");
    assert_eq!(asked.mouse_to, Some([1.0, 2.0]));
    let mut client = started("setmousetarget(3);", Spec::default(), &[]);
    let done = client
        .with(|program, progs, lent| program.tell(progs, lent, super::Event::GameCommand(b"")));
    let failed = format!("{:?}", done.err());
    assert!(failed.contains("not a valid destination"), "{failed}");
}

// spec CSM-24.5: a program may have a cursor of its own, and learns whether there is any
#[test]
fn a_program_has_a_cursor() {
    let body = "print(ftos(getcursormode(0)), ftos(getcursormode(1)), ftos(getmousetarget()));
        setcursormode(1, \"gfx/hand\", '3 4');
        print(ftos(getcursormode(0)), ftos(getcursormode(1)), ftos(getmousetarget()));";
    let mut client = started(body, Spec::default(), &[]);
    assert_eq!(client.command(), "001112");
    let hand = Some(Cursor {
        picture: b"gfx/hand".to_vec(),
        hotspot: [3.0, 4.0],
        scale: 1.0,
    });
    let first = client.program.take_asked();
    assert_eq!((first.mouse, &first.cursor), (MouseUse::Place, &hand));
    // The program keeps its cursor until it asks for another.
    assert_eq!(client.program.take_asked().cursor, hand);
    assert_eq!(
        asked("setcursormode(1, \"a\"); setcursormode(0);").mouse,
        MouseUse::Moves
    );
    assert_eq!(
        asked("setcursormode(1, \"a\"); setcursormode(1, \"\");").cursor,
        None
    );

    let show = "print(ftos(getcursormode(0)), ftos(getcursormode(1)));";
    let mut spec = Spec::default();
    spec.frame.covers.insert(Cover::Menu);
    assert_eq!(started(show, spec, &[]).command(), "01");
    let spec = Spec {
        settings: &[("cl_prydoncursor", "1")],
        ..Spec::default()
    };
    assert_eq!(started(show, spec, &[]).command(), "01");
}

/// A client with a game controller, a larger screen, two games and a video on the shader `film`.
#[derive(Default)]
struct Equipped {
    film: Rc<Film>,
    closed: RefCell<Vec<u8>>,
}

#[derive(Default)]
struct Film {
    state: Cell<VideoState>,
    log: RefCell<String>,
}

impl Film {
    fn note(&self, what: &str) {
        self.log.borrow_mut().push_str(what);
    }
}

impl Video for Film {
    fn state(&self) -> VideoState {
        self.state.get()
    }

    fn set_state(&self, state: VideoState) {
        self.state.set(state);
    }

    fn restart(&self) {
        self.note("restart;");
    }

    fn size(&self) -> ([i32; 2], f32) {
        ([64, 32], 2.0)
    }

    fn command(&self, command: &[u8]) {
        self.note(&format!("{};", String::from_utf8_lossy(command)));
    }

    fn key(&self, key: KeyNumber, character: i32, event: i32) {
        self.note(&format!("{} {character} {event};", key.number()));
    }

    fn point(&self, [across, down]: [f32; 2]) {
        self.note(&format!("at {across} {down};"));
    }

    fn resize(&self, [width, height]: [i32; 2]) {
        self.note(&format!("size {width} {height};"));
    }

    fn property(&self, name: &[u8]) -> Option<Vec<u8>> {
        (name == b"title").then(|| b"A film".to_vec())
    }
}

impl Devices for Equipped {
    fn screen_sizes(&self) -> Vec<[i32; 2]> {
        vec![[100, 50], [200, 100]]
    }

    fn desktop_size(&self) -> Option<[i32; 2]> {
        Some([3000, 2000])
    }

    fn controller(&self, device: i32) -> Controller {
        match device {
            2 => Controller::PlayStation,
            _ => Controller::Missing,
        }
    }

    fn game_dir(&self, place: GameDirPlace) -> Option<GameDir> {
        let folder: &[u8] = match place {
            GameDirPlace::Current => b"now",
            GameDirPlace::Listed(1) => b"mod",
            GameDirPlace::Listed(_) => return None,
        };
        Some(GameDir {
            folder: folder.to_vec(),
            folders: [b"id1;", folder].concat(),
            description: Some(b"A mod".to_vec()),
            ..GameDir::default()
        })
    }

    fn open_video(&self, shader: &[u8], file: &[u8]) -> bool {
        self.film.state.set(VideoState::Playing);
        shader == b"film" && file == b"a.roq"
    }

    fn video(&self, shader: Option<&[u8]>) -> Option<Rc<dyn Video>> {
        let is_here = shader.is_none_or(|shader| shader == b"film");
        let film: Rc<dyn Video> = Rc::<Film>::clone(&self.film);
        is_here.then_some(film)
    }

    fn close_video(&self, shader: &[u8]) {
        self.closed.borrow_mut().extend_from_slice(shader);
    }
}

fn equipped(body: &str, source: &str) -> (String, Rc<Equipped>, Asked) {
    let devices = Rc::new(Equipped::default());
    let spec = Spec {
        source,
        devices: ClientDevices::new(Rc::<Equipped>::clone(&devices)),
        ..Spec::default()
    };
    let mut client = started(body, spec, &[]);
    let text = client.command();
    (text, devices, client.program.take_asked())
}

// spec CSM-24.6: a program learns what its controllers are, and has them shake and shine
#[test]
fn a_program_has_a_controller() {
    let source = "void(float device, float type) Controller_Type = {
        print(sprintf(\"%g is %g;\", device, type)); };\n";
    let body = "print(ftos(gp_getlayout(2)), ftos(gp_getlayout(1)), \";\");
        controller_query(2);
        controller_rumble(2, 65535, 65537, 200);
        controller_rumbletriggers(2, 5, 6, 7);
        gp_setledcolor(2, '1 0 0.5');
        local int *bytes = memalloc(4);
        *bytes = 0x04030201i;
        gp_settriggerfx(2, bytes, 4);";
    let (text, _, asked) = equipped(body, source);
    assert_eq!(text, "30;2 is 3;");
    assert_eq!(
        asked.controllers,
        [
            ControllerEffect::Rumble(2, [65535, 1], 200),
            ControllerEffect::RumbleTriggers(2, [5, 6], 7),
            ControllerEffect::Light(2, Vec3::new(1.0, 0.0, 0.5)),
            ControllerEffect::Triggers(2, vec![1, 2, 3, 4]),
        ]
    );
    // A program without the function is told nothing.
    assert_eq!(equipped("controller_query(2);", "").0, "");
}

// spec CSM-25.1: whether the game is a recording, and whether this client runs its server
// spec CSM-25.3: the window's title, a copied text and a shader that looks like another
#[test]
fn a_program_knows_its_client() {
    let of = |playback, hosting| {
        let mut spec = Spec::default();
        spec.frame.playback = playback;
        spec.frame.hosting = hosting;
        started("print(ftos(isdemo()), \" \", ftos(isserver()));", spec, &[]).command()
    };
    assert_eq!(of(Playback::Live, Hosting::Elsewhere), "0 0");
    assert_eq!(of(Playback::Demo, Hosting::Alone), "1 0.5");
    assert_eq!(of(Playback::MultiView, Hosting::Shared), "2 1");

    let mut client = started(
        "setwindowcaption(\"My game\"); clipboard_set(0, \"one\"); clipboard_set(1, \"two\");
         remapshader(\"wall\", \"glass\", 2);",
        Spec::default(),
        &[],
    );
    client.command();
    let asked = client.program.take_asked();
    assert_eq!(asked.caption, b"My game");
    assert_eq!(
        asked.copied,
        [
            (Clipboard::Copied, b"one".to_vec()),
            (Clipboard::Selected, b"two".to_vec())
        ]
    );
    let remap = Drawing::Remap(b"wall".to_vec(), b"glass".to_vec(), 2.0);
    assert_eq!(asked.drawings, [remap]);
    let later = client.program.take_asked();
    assert_eq!((later.caption, later.copied), (b"My game".to_vec(), vec![]));
}

// spec CSM-25.2: the sizes of the screen, the smaller first, and that of the desktop
#[test]
fn a_program_lists_the_sizes_of_the_screen() {
    let body = "for (float i = -2; i < 3; i++) print(sprintf(\"%v,\", getresolution(i)));";
    assert_eq!(
        equipped(body, "").0,
        "0 0 0,3000 2000 1,100 50 1,200 100 1,0 0 0,"
    );
    let body = "vector last = '0 0'; float i;
        for (i = 0; getresolution(i) != '0 0 0'; i++) {
            vector next = getresolution(i);
            if (next_x < last_x || (next_x == last_x && next_y <= last_y)) print(\"wrong\");
            last = next;
        }
        print(sprintf(\"%v %v %g\", getresolution(-1), getresolution(0), i));";
    assert_eq!(said(body, &[]), "0 0 0 640 480 1 31");
}

// spec CSM-25.4: a program reads and changes what a player tells the server
#[test]
fn a_program_changes_what_a_player_tells() {
    let body = "print(getlocaluserinfo(1, \"team\"));
        setlocaluserinfo(1, \"team\", \"red\");
        setlocaluserinfo(0, \"name\", \"Ranger\");
        local int *bytes = memalloc(8);
        *bytes = 0x00420041i;
        setlocaluserinfoblob(1, \"b\", bytes, 3);
        print(sprintf(\"%i\", getlocaluserinfoblob(1, \"b\", __NULL__, 0i)), getlocaluserinfo(1, \"b\"));
        print(sprintf(\"%i\", getlocaluserinfoblob(1, \"b\", &bytes[1], 2i)));
        print(sprintf(\"%i\", bytes[1]));
        print(getlocaluserinfo(1, \"team\"), getlocaluserinfo(0, \"team\"), cvar_string(\"name\"));
        setlocaluserinfo(1, \"team\", \"\");";
    let spec = Spec {
        source: "string(string name) cvar_string = #448;\n",
        settings: &[("name", "Player")],
        ..Spec::default()
    };
    let mut client = started(body, spec, &[]);
    assert_eq!(client.command(), "3A265redRanger");
    let [first, second, ..] = &client.frame.user_info;
    assert_eq!(first.get(b"name"), b"Ranger");
    let kept: Vec<_> = second.iter().collect();
    assert_eq!(kept, [(&b"b"[..], &b"A\0B"[..])]);

    for (body, message) in [
        ("getlocaluserinfo(4, \"a\");", "invalid seat"),
        (
            "getlocaluserinfoblob(-1, \"a\", __NULL__, 0i);",
            "invalid seat",
        ),
        (
            "setlocaluserinfoblob(0, \"a\", (void*)-1i, 4i);",
            "invalid pointer",
        ),
    ] {
        let mut client = started(body, Spec::default(), &[]);
        let done = client
            .with(|program, progs, lent| program.tell(progs, lent, super::Event::GameCommand(b"")));
        let failed = format!("{:?}", done.err());
        assert!(failed.contains(message), "{failed}");
    }
}

// spec CSM-25.5: the games that the client can change to, and the one it plays
// spec CSM-25.6: no packages are listed, and nothing is sent
#[test]
fn a_program_lists_the_games() {
    let body = "for (float i = -1; i < 3; i++)
            print(getgamedirinfo(i, 0), \"|\", getgamedirinfo(i, 1), \"|\", getgamedirinfo(i, 3), \"|\", getgamedirinfo(i, 5), \";\");
        if (getgamedirinfo(1, 2) == __NULL__ && getgamedirinfo(-2, 0) == __NULL__) print(\"none\");
        if (getpackagemanagerinfo(0i, 0i) == __NULL__) print(\" none\");
        print(\" \", ftos(sendpacket(\"127.0.0.1\", \"ping\")));";
    assert_eq!(
        equipped(body, "").0,
        "now|A mod|fs_changegame 0\n|id1;now;|||;mod|A mod|fs_changegame 2\n|id1;mod;|||;none none 1"
    );
}

// spec CSM-26.1: there are no servers
// spec CSM-26.2: a key has a number, a new one when the engine does not know it
#[test]
fn a_program_finds_no_servers() {
    let body = "refreshhostcache(); resethostcachemasks(); resorthostcache();
        sethostcachemaskstring(0, 1, \"dm\", 0); sethostcachemasknumber(512, 4, 1, 3);
        sethostcachesort(gethostcacheindexforkey(\"numplayers\"), 3);
        for (float i = 0; i < 9; i++) print(ftos(gethostcachevalue(i)));
        print(\"|\", gethostcachestring(1, 0), ftos(gethostcachenumber(1, 0)), \"|\");
        addwantedhostcachekey(\"mine\");
        print(ftos(gethostcacheindexforkey(\"other\")), \" \", ftos(gethostcacheindexforkey(\"mine\")));
        print(\" \", ftos(gethostcacheindexforkey(\"player3\")), \" \", ftos(gethostcacheindexforkey(\"cname\")));
        if (getextresponse() == __NULL__) print(\" none\");
        for (float i = 0; i < 70; i++) addwantedhostcachekey(ftos(i));
        print(\" \", ftos(gethostcacheindexforkey(\"mine\")));";
    assert_eq!(said(body, &[]), "000000410|-1|280 279 27 3 none 23");
}

// spec CSM-27.1: a shader shows a video when the client can play it
// spec CSM-27.2: a program tells its video of keys and the mouse, and asks how it is
#[test]
fn a_program_shows_a_video() {
    let body = "print(ftos(cin_open(\"film\", \"a.roq\")), ftos(cin_open(\"film\")), \"|\");
        cin_setstate(\"film\", 3); print(ftos(cin_getstate(\"film\")), ftos(cin_getstate()));
        cin_setstate(\"film\", 9); print(ftos(cin_getstate(\"film\")), ftos(cin_getstate(\"no\")), \"|\");
        cin_restart(\"film\"); gecko_navigate(\"film\", \"go\");
        print(ftos(gecko_keyevent(\"film\", 97, 1)), ftos(gecko_keyevent(\"film\", 512, 0)));
        print(ftos(gecko_keyevent(\"film\", 97, 1, 65)), ftos(gecko_keyevent(\"no\", 97, 1)), \"|\");
        gecko_mousemove(\"film\", 0.5, 0.25); gecko_resize(\"film\", 20, 10);
        print(sprintf(\"%v|%v|\", gecko_get_texture_extent(\"film\"), gecko_get_texture_extent(\"no\")));
        print(gecko_getproperty(\"film\", \"title\"));
        if (gecko_getproperty(\"film\", \"x\") == __NULL__) print(\" none\");
        cin_close(\"film\");";
    let (text, devices, _) = equipped(body, "");
    assert_eq!(text, "10|3330|1110|64 32 2|0 0 0|A film none");
    assert_eq!(
        *devices.film.log.borrow(),
        "restart;go;97 97 1;178 0 0;97 65 1;at 0.5 0.25;size 20 10;"
    );
    assert_eq!(*devices.closed.borrow(), b"film");
    // A client that plays no video.
    let body = "print(ftos(cin_open(\"film\", \"a.roq\")), ftos(cin_getstate()));
        cin_close(\"film\"); cin_restart(\"film\"); cin_setstate(\"film\", 1);
        gecko_navigate(\"film\", \"go\"); gecko_mousemove(\"film\", 0, 0); gecko_resize(\"film\", 1, 1);";
    assert_eq!(said(body, &[]), "00");
}
