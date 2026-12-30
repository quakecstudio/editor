// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The consoles of a client, as a program has them, draws them and gives them the keys.

#![expect(clippy::panic, reason = "test code: a panic is a failed test")]

use std::rc::Rc;

use qc_builtins::fte::funstring::{Drawn, shown_text};
use qs_bytes::unicode::Encoding;

use super::super::{
    Asked, ClientDevices, Clipboard, Completion, Completions, Cover, Devices, Drawing, Font, Heard,
    Part, Text,
};
use super::{Client, ClientFrame, Event, Going, Hosting, Input, Player, Spec};
use crate::fteqw::consoles::{Align, PrintRules};
use crate::fteqw::input_line::InputLine;
use crate::fteqw::keys::KeyNumber;

const BUILTINS: &str = "
string(string conname, string field, optional string newvalue) con_getset = #391;
void(string conname, string messagefmt, ...) con_printf = #392;
void(string conname, vector pos, vector size, float fontsize) con_draw = #393;
float(string conname, float inevtype, float parama, float paramb, float paramc) con_input = #394;
float said;
";
/// A program that shows the main console and gives it what the player does.
const TERMINAL: &str = "
float(float kind, float a, float b, float c) CSQC_InputEvent = { return con_input(\"\", kind, a, b, c); };
void(string s) GameCommand = { con_draw(\"\", '0 0', '160 80', 8); };
void() CSQC_WorldLoaded = { con_input(\"\", 5, 0, 1, 0); };
";
const ENTER: i32 = 13;
const LEFT_BUTTON: i32 = 178;

/// A client whose glyphs are 16 dots wide, 8 units, and which knows a few commands.
struct Terminal;

impl Devices for Terminal {
    fn glyph_width(&self, _font: &Font, _glyph: Drawn) -> i32 {
        16
    }

    fn picture_size(&self, name: &[u8]) -> Option<[i32; 2]> {
        (name == b"gfx/a.lmp").then_some([32, 16])
    }

    fn completions(&self, line: &[u8]) -> Completions {
        let known = ["god", "map", "maxplayers", "say"];
        let found: Vec<_> = known
            .into_iter()
            .filter(|name| !line.is_empty() && name.as_bytes().starts_with(line))
            .map(|name| Completion {
                text: name.into(),
                description: (name == "god").then(|| b"Never die".to_vec()),
                ..Completion::default()
            })
            .collect();
        let common = match &*found {
            [] => None,
            [one] => Some(one.text.clone()),
            _ => Some(b"ma".to_vec()),
        };
        Completions {
            common,
            found,
            more: 0,
        }
    }

    fn copied_text(&self, clipboard: Clipboard) -> Option<Vec<u8>> {
        (clipboard == Clipboard::Copied).then(|| b"one\ntwo".to_vec())
    }
}

fn started(source: &str, spec: Spec<'_>) -> Client {
    let source = format!("{BUILTINS}{source}");
    let mut client = Spec {
        source: &source,
        devices: ClientDevices::new(Rc::new(Terminal)),
        ..spec
    }
    .start();
    client.printed();
    client.program.take_asked();
    client.program.take_commands();
    client
}

/// What a program prints that does `body`.
fn said(body: &str) -> String {
    started(
        &format!("void(string s) GameCommand = {{ {body} }};"),
        Spec::default(),
    )
    .command()
}

/// The rows of text that a program draws, from the top, each with its indent in glyphs.
fn rows(asked: &Asked) -> Vec<(f32, String)> {
    let texts = asked.drawings.iter().filter_map(|drawing| match drawing {
        Drawing::Text(Text { glyphs, .. }) => Some(glyphs),
        _ => None,
    });
    let mut rows: Vec<(f32, String)> = Vec::new();
    for placed in texts.flatten() {
        let [x, y] = placed.corner;
        let glyph = char::from_u32(placed.glyph.code).unwrap();
        let place = rows.iter().position(|(row, _)| (row - y).abs() < 0.1);
        let place = place.unwrap_or_else(|| {
            rows.push((y, String::new()));
            rows.len().saturating_sub(1)
        });
        let row = &mut rows[place].1;
        while f32::from(u8::try_from(row.chars().count()).unwrap()) * 8.0 < x {
            row.push(' ');
        }
        row.push(glyph);
    }
    rows.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    rows
}

fn texts(asked: &Asked) -> Vec<String> {
    rows(asked).into_iter().map(|(_, text)| text).collect()
}

fn drawn_by(body: &str) -> Vec<(f32, String)> {
    let mut client = started(
        &format!("void(string s) GameCommand = {{ {body} }};"),
        Spec::default(),
    );
    client.command();
    rows(&client.program.take_asked())
}

impl Client {
    fn key(&mut self, going: Going, key: i32, character: i32) -> bool {
        self.tell(Event::Input(Input::Key {
            going,
            key: KeyNumber::new(key),
            character,
            device: 0,
        }))
    }

    /// Types `text`; whether the program took all of it.
    fn types(&mut self, text: &str) -> bool {
        let mut takes = true;
        for byte in text.bytes() {
            takes &= self.key(Going::Down, i32::from(byte), i32::from(byte));
        }
        takes
    }

    fn holds(&mut self, key: KeyNumber) {
        self.frame.keys.press(key);
    }

    /// Moves the mouse to a glyph of a row, both from 0, of a console at the corner.
    fn points(&mut self, column: f32, row: f32) {
        self.tell(Event::Input(Input::MouseAt {
            place: [column * 16.0 + 4.0, row * 16.0 + 8.0],
            device: 0,
        }));
    }

    /// Clicks there, with a drawing before and after: what that asks for, and what it prints.
    fn clicks(&mut self, column: f32, row: f32) -> (Asked, String) {
        self.points(column, row);
        self.command();
        self.program.take_asked();
        self.key(Going::Down, LEFT_BUTTON, 0);
        self.key(Going::Up, LEFT_BUTTON, 0);
        let printed = self.command();
        (self.program.take_asked(), printed)
    }

    fn typed(&self) -> String {
        String::from_utf8(self.frame.consoles.input.text().to_vec()).unwrap()
    }

    fn commands(&mut self) -> String {
        String::from_utf8(self.program.take_commands()).unwrap()
    }

    /// The rows as they are drawn now.
    fn seen(&mut self) -> Vec<String> {
        self.command();
        texts(&self.program.take_asked())
    }
}

fn terminal() -> Client {
    terminal_with(Spec::default())
}

fn terminal_with(spec: Spec<'_>) -> Client {
    started(TERMINAL, spec)
}

fn print_to_main(client: &mut Client, text: &str) {
    let console = client.frame.consoles.current();
    let rules = PrintRules {
        encoding: Encoding::Quake,
        most_lines: 100,
        stamp: Vec::new(),
        align: Align::Left,
    };
    let console = client.frame.consoles.get_mut(console).unwrap();
    console.print(text.as_bytes(), &rules);
}

// spec CSM-28.1: only `con_printf` makes a console, and an unknown one has no fields
// spec CSM-28.2: `next` goes through the consoles, and gives no text after the last
#[test]
fn a_program_makes_consoles_and_goes_through_them() {
    let body = "
        print(con_getset(\"a\", \"title\") == __NULL__ ? \"none \" : \"one \");
        con_draw(\"a\", '0 0', '10 10', 8);
        print(con_getset(\"a\", \"title\") == __NULL__ ? \"none \" : \"one \");
        con_printf(\"a\", \"%s\\n\", \"hello\");
        con_printf(\"b\", \"%g\\n\", 3);
        print(con_getset(\"\", \"title\"), \" \");
        string name = \"\";
        while ((name = con_getset(name, \"next\")) != __NULL__) print(name, \" \");
        print(con_getset(\"head\", \"next\"), \" \", con_getset(\"current\", \"title\"), \" \");
        print(con_getset(\"a\", \"nothing\") == __NULL__ ? \"none\" : \"one\");";
    assert_eq!(said(body), "none none MAIN a b a MAIN none");
}

// spec CSM-28.2: a field gives what it was, and then has what the third parameter says
// spec CSM-28.3: what each field is
#[test]
fn a_console_has_fields_that_a_program_changes() {
    let fields = [
        ("title", "The title"),
        ("unseen", "0"),
        ("markup", "2"),
        ("markup", "0"),
        ("markup", "7"),
        ("forceutf8", "1"),
        ("hidden", "1"),
        ("linecount", "5"),
        ("unseen", "3"),
        ("backimage", "gfx/a.lmp"),
        ("name", ""),
        ("name", "b"),
    ];
    let changes = fields.map(|(field, value)| {
        let get = format!("con_getset(\"a\", \"{field}\"");
        format!("print({get}), \"-\", {get}, \"{value}\"), \" \");")
    });
    let changes = changes.concat();
    let body = format!(
        "con_printf(\"a\", \"1\\n2\\n\"); {changes}
        print(con_getset(\"a\", \"title\") == __NULL__ ? \"none \" : \"one \");
        print(con_getset(\"b\", \"title\"), \" \", con_getset(\"b\", \"backimage\"), \" \", con_getset(\"b\", \"clear\", \"1\"),
            con_getset(\"b\", \"clear\"), \" \", con_getset(\"b\", \"close\", \"1\"));
        print(con_getset(\"b\", \"title\") == __NULL__ ? \" none\" : \" one\");
        con_getset(\"\", \"name\", \"x\");
        print(con_getset(\"\", \"title\"));"
    );
    let expected =
        "a-a 1-1 1-1 2-2 0-0 0-0 0-0 2-2 5-5 - a-a a-a none The title gfx/a.lmp 01 0 noneMAIN";
    assert_eq!(said(&body), expected);
}

// spec CSM-28.3: a console that shows a video gives the name of the video's shader
#[test]
fn a_console_may_show_a_video() {
    let body = "con_printf(\"a\", \"\\n\");
        con_getset(\"a\", \"backimage\", \"gfx/a.lmp\");
        print(con_getset(\"a\", \"backvideomap\", \"video/x.roq\"), \" \", con_getset(\"a\", \"backimage\"));";
    assert_eq!(said(body), "gfx/a.lmp consolevid_a");
}

// spec CSM-28.4: marks are read as text is printed, a carriage return has the line start again, and
// the oldest lines go
// spec CSM-28.5: the newest line is at the bottom, and what does not fit in the width goes on below
#[test]
fn a_console_is_drawn_from_the_bottom() {
    let drawn = drawn_by(
        "con_printf(\"a\", \"gone\\none ^1two\\nold\\rnew three\\n\");
        con_draw(\"a\", '0 0', '48 40', 8);",
    );
    let expected = [
        (0.0, "gone"),
        (8.0, "one"),
        (16.0, "two"),
        (24.0, "new"),
        (32.0, "three"),
    ];
    let expected = expected.map(|(y, text)| (y, text.to_owned()));
    // The rows that are above the console are not drawn.
    assert_eq!(drawn, expected);
    let most = Spec {
        settings: &[
            ("con_maxlines", "2"),
            ("con_timestamps", "1"),
            ("con_timeformat", "<%%>"),
        ],
        ..Spec::default()
    };
    let source = "void(string s) GameCommand = {
        con_printf(\"a\", \"1\\n2\\n3\\n4\\n\");
        con_draw(\"a\", '0 0', '80 80', 8);
        print(con_getset(\"a\", \"linecount\")); };";
    let mut client = started(source, most);
    assert_eq!(client.command(), "2");
    assert_eq!(texts(&client.program.take_asked()), ["<%>3", "<%>4"]);
}

// spec CSM-28.5: a line that starts with a link without a text has a picture beside its text
#[test]
fn a_line_may_start_with_a_picture() {
    let source = "void(string s) GameCommand = {
        con_printf(\"a\", \"^[\\\\img\\\\gfx/a.lmp\\\\w\\\\32^]beside\\n\");
        con_draw(\"a\", '0 0', '160 80', 8); };";
    let mut client = started(source, Spec::default());
    client.command();
    let asked = client.program.take_asked();
    let Some(Drawing::Polygons(picture)) = asked.drawings.first() else {
        panic!("no picture");
    };
    assert_eq!(picture.style.shader, b"gfx/a.lmp");
    // 32 dots of a row of 8, on rows of 16 dots, are 64 dots or 32 units.
    let [first, _, last, _] = [0, 1, 2, 3].map(|corner| picture.vertices[corner].place);
    assert_eq!((last - first).get(), [32.0, 16.0, 0.0]);
    let [(_, text)] = &*rows(&asked) else {
        panic!("not one row");
    };
    assert_eq!(text, "    beside");
}

// spec CSM-28.14: the address of an image is no picture
#[test]
fn an_image_in_memory_is_not_shown() {
    let source = "void(string s) GameCommand = {
        con_printf(\"a\", \"^[\\\\imgptr\\\\1234^]text\\n\");
        con_draw(\"a\", '0 0', '160 80', 8); };";
    let mut client = started(source, Spec::default());
    assert_eq!(client.seen(), ["text"]);
}

// spec CSM-28.6: the wheel and the page keys move the text, and `^` marks say that there is more
#[test]
fn the_wheel_moves_the_text() {
    let mut client = terminal();
    for line in 0..20 {
        print_to_main(&mut client, &format!("line {line}\n"));
    }
    assert_eq!(client.seen().last().unwrap(), "]");
    assert!(client.seen().iter().any(|row| row == "line 19"));
    const PAGE_UP: i32 = 142;
    const PAGE_DOWN: i32 = 141;
    for _ in 0..3 {
        assert!(client.key(Going::Down, PAGE_UP, 0));
    }
    let seen = client.seen();
    assert!(seen.iter().any(|row| row.starts_with("^   ^")), "{seen:?}");
    assert!(!seen.iter().any(|row| row == "line 19"));
    for _ in 0..3 {
        client.key(Going::Down, PAGE_DOWN, 0);
    }
    assert!(client.seen().iter().any(|row| row == "line 19"));
}

// spec CSM-28.6: a key that the player did not press does nothing, and neither does the mouse over a
// console that the client shows
#[test]
fn a_program_cannot_type_for_the_player() {
    let source = "void(string s) GameCommand = { print(ftos(con_input(\"\", 0, 0, 'x', 0))); };
        float(float kind, float a, float b, float c) CSQC_InputEvent = {
            print(ftos(con_input(\"\", kind, a, b + (kind == 0 && a == 97), c)));
            return 1; };";
    let source = source.replace("'x'", "120");
    let mut client = started(&source, Spec::default());
    assert_eq!(client.command(), "0");
    client.types("ab");
    assert_eq!(client.printed(), "01");
    assert_eq!(client.typed(), "b");
    client.points(1.0, 1.0);
    client.frame.covers.insert(Cover::Console);
    client.points(1.0, 1.0);
    assert_eq!(client.printed(), "10");
}

// spec CSM-28.7: text that the mouse is dragged over is copied, without its marks
#[test]
fn dragging_the_mouse_copies_text() {
    let mut client = terminal();
    print_to_main(&mut client, "one ^1two^7 three\nfour five\n");
    let seen = client.seen();
    assert_eq!(seen[..2], ["one two three", "four five"]);
    // The rows are the last ones above the line that is typed.
    client.points(4.0, 7.0);
    client.command();
    client.key(Going::Down, LEFT_BUTTON, 0);
    client.points(3.0, 8.0);
    client.command();
    client.program.take_asked();
    client.frame.now += 1.0;
    client.key(Going::Up, LEFT_BUTTON, 0);
    client.command();
    let asked = client.program.take_asked();
    let copied = [(Clipboard::Selected, b"two three\nfour".to_vec())];
    assert_eq!(asked.copied, copied);
    // It stays selected, and is copied with ctrl and C.
    client.holds(KeyNumber::LEFT_CTRL);
    client.types("c");
    let copied = [(Clipboard::Copied, b"two three\nfour".to_vec())];
    assert_eq!(client.program.take_asked().copied, copied);
}

// spec CSM-28.7: a double click takes the whole word
#[test]
fn a_double_click_copies_a_word() {
    let mut client = terminal();
    print_to_main(&mut client, "see maps/e1m1.bsp\n");
    assert_eq!(client.clicks(10.0, 8.0).0.copied, []);
    client.command();
    client.key(Going::Down, LEFT_BUTTON, 0);
    let copied = client.program.take_asked().copied;
    assert_eq!(copied, [(Clipboard::Selected, b"maps/e1m1.bsp".to_vec())]);
}

// spec CSM-28.12: a link is first the program's, with its text and its keys
#[test]
fn a_link_is_told_to_the_program() {
    let source = format!(
        "{TERMINAL} float(string text, string about) CSQC_ConsoleLink = {{ print(text, \"|\", about); return 1; }};"
    );
    let mut client = started(&source, Spec::default());
    print_to_main(&mut client, "a ^[link\\map\\e1m1^] here\n");
    let (_, printed) = client.clicks(4.0, 8.0);
    assert_eq!(printed, "link|\\map\\e1m1");
    assert_eq!(client.commands(), "");
}

/// What the click on a link that is all of a line has the console run.
fn followed(client: &mut Client, link: &str) -> (String, String) {
    print_to_main(client, &format!("^[{link}^]\n"));
    // Not so soon after the last click that it is a double one.
    client.frame.now += 1.0;
    let (_, printed) = client.clicks(0.0, 8.0);
    (client.commands(), printed)
}

// spec CSM-28.12: what the engine does with a link that the program leaves to it
#[test]
fn links_run_commands() {
    let mut client = terminal();
    let links = [
        ("play\\map\\e1m1", "\nmap \"e1m1\"\n"),
        (
            "list\\dir\\maps",
            "\necho Contents of maps:\ndir \"maps\"\n",
        ),
        ("chat\\say\\hello", "\nsay hello\n"),
        ("bad\\map\\a;quit\\impulse\\9", "\nimpulse 9\n"),
        ("none\\other\\x", ""),
    ];
    for (link, command) in links {
        assert_eq!(followed(&mut client, link).0, command, "{link}");
    }
    let (_, printed) = followed(&mut client, "words\\echo\\some words");
    assert_eq!(printed, "some words\n");
    followed(&mut client, "typed\\type\\give all");
    assert_eq!(client.typed(), "give all");
    followed(&mut client, "^3/god");
    assert_eq!(client.typed(), "/god");
    let seen = client.seen();
    assert!(seen.iter().any(|row| row == "god: Never die"), "{seen:?}");
}

fn player(name: &str) -> Player {
    Player {
        name: name.into(),
        frags: 5,
        ping: 30,
        ..Player::default()
    }
}

// spec CSM-28.13: a link that names a player says who that is, with links for what can be done
#[test]
fn a_link_of_a_player_has_links_below_the_text() {
    let players = vec![player("me"), player("you"), Player::default()];
    let frame = |hosting| ClientFrame {
        players: players.clone(),
        hosting,
        ..Spec::default().frame
    };
    let shown = |hosting, link: &str| {
        let mut client = terminal_with(Spec {
            frame: frame(hosting),
            ..Spec::default()
        });
        followed(&mut client, link);
        let console = client.frame.consoles.current();
        let console = client.frame.consoles.get(console).unwrap();
        let line = console.last_footer().and_then(|place| console.line(place));
        let line = line.map_or_else(Vec::new, |line| line.text.clone());
        let encoding = Encoding::Utf8Forced;
        let text = shown_text(&line, 1000, encoding);
        String::from_utf8(text).unwrap()
    };
    let me = "me\\player\\0";
    let you = "you\\player\\1";
    assert_eq!(
        shown(Hosting::Elsewhere, me),
        "# me: 5f 30ms Suicide Disconnect"
    );
    assert_eq!(
        shown(Hosting::Alone, me),
        "# me: 5f 30ms Suicide Noclip Fly God Give"
    );
    assert_eq!(shown(Hosting::Elsewhere, you), "# you: 5f 30ms Ignore Mute");
    assert_eq!(
        shown(Hosting::Shared, you),
        "# you: 5f 30ms Ignore Mute Kick Ban"
    );
    assert_eq!(shown(Hosting::Shared, "nobody\\player\\2"), "");
}

// spec CSM-28.13: what each of those links does
#[test]
fn a_player_is_muted_watched_and_kicked() {
    let mut client = terminal_with(Spec {
        frame: ClientFrame {
            players: vec![player("me"), player("you")],
            ..Spec::default().frame
        },
        ..Spec::default()
    });
    let act = |client: &mut Client, action: &str| {
        followed(client, &format!("x\\player\\1\\action\\{action}"))
    };
    let heard = |client: &Client| {
        let you = &client.frame.players[1];
        (you.words, you.voice)
    };
    assert_eq!(act(&mut client, "mute").1, "^[you\\player\\1^] muted\n");
    assert_eq!(heard(&client), (Heard::Yes, Heard::Ignored));
    assert_eq!(act(&mut client, "ignore").1, "^[you\\player\\1^] ignored\n");
    assert_eq!(heard(&client), (Heard::Ignored, Heard::Ignored));
    assert_eq!(
        act(&mut client, "ignore").1,
        "^[you\\player\\1^] unignored\n"
    );
    assert_eq!(heard(&client), (Heard::Yes, Heard::Yes));
    assert_eq!(act(&mut client, "kick").0, "\nrcon kick you\n");
    assert_eq!(act(&mut client, "ban").0, "\nrcon banname you QuickBan\n");
    assert_eq!(act(&mut client, "spec").1, "Not spectating.\n");
    client.frame.players[0].part = Part::Watching;
    assert_eq!(act(&mut client, "spec").0, "\ntrack \"you\"\n");
    client.frame.hosting = Hosting::Shared;
    assert_eq!(act(&mut client, "kick").0, "\nclientkick 1\n");
    assert_eq!(act(&mut client, "ban").0, "\nbanname you QuickBan\n");
}

// spec CSM-28.8: the line that is typed has a cursor that blinks, and a console that has not the
// keys does not show it
// spec CSM-28.10: the line is run and printed, and the up arrow brings it back
#[test]
fn a_player_types_a_command() {
    const UP: i32 = 132;
    let mut client = terminal();
    assert!(client.types("gox"));
    assert!(client.key(Going::Down, 127, 127));
    client.types("d");
    // At a whole second the cursor is not seen, and a quarter later it is.
    assert_eq!(client.seen(), ["]god"]);
    client.frame.now += 0.25;
    assert_eq!(client.seen(), ["]god\u{e00b}"]);
    client.key(Going::Down, ENTER, 13);
    assert_eq!(client.printed(), "]god\n");
    assert_eq!(client.commands(), "god\n");
    assert_eq!(client.typed(), "");
    client.key(Going::Down, UP, 0);
    assert_eq!(client.typed(), "god");
    let console = client.frame.consoles.current();
    client.frame.consoles.get_mut(console).unwrap().has_keys = false;
    assert_eq!(client.seen(), [""; 0]);
}

// spec CSM-28.8: the rest of the command that the line may become is shown
// spec CSM-28.11: the tabulator writes what all of them start with, then goes through them
#[test]
fn a_line_is_completed() {
    const TAB: i32 = 9;
    let mut client = terminal();
    client.types("g");
    assert_eq!(client.seen(), ["]god"]);
    client.key(Going::Down, TAB, 9);
    assert_eq!(client.typed(), "/god ");
    client.frame.consoles.input = InputLine::default();
    client.types("m");
    client.key(Going::Down, TAB, 9);
    assert_eq!(client.typed(), "/ma");
    assert_eq!(client.seen(), ["/map    /maxplayers", "]/map"]);
    client.key(Going::Down, TAB, 9);
    assert_eq!(client.seen().last().unwrap(), "]/maxplayers");
    // Enter takes the chosen one first, and runs it the next time.
    client.key(Going::Down, ENTER, 13);
    assert_eq!(
        (client.typed(), client.commands()),
        ("/maxplayers ".to_owned(), String::new())
    );
    client.key(Going::Down, ENTER, 13);
    assert_eq!(client.commands(), "maxplayers \n");
}

// spec CSM-28.10: a line that starts with no command is said to the others, once there are any
#[test]
fn a_line_without_a_command_is_said() {
    let mut client = terminal();
    let enters = |client: &mut Client, text: &str| {
        client.types(text);
        client.key(Going::Down, ENTER, 13);
        (client.commands(), client.printed())
    };
    let said = |command: &str, echo: &str| (command.to_owned(), echo.to_owned());
    assert_eq!(enters(&mut client, "hello"), said("say hello\n", ""));
    assert_eq!(enters(&mut client, " god"), said("say god\n", ""));
    assert_eq!(enters(&mut client, "god 1"), said("god 1\n", "]god 1\n"));
    assert_eq!(enters(&mut client, "/hello"), said("hello\n", "]/hello\n"));
    client.holds(KeyNumber::LEFT_CTRL);
    client.frame.consoles.input.insert(b"us");
    client.key(Going::Down, ENTER, 13);
    assert_eq!(client.commands(), "say_team us\n");
    client.frame.keys.let_go(KeyNumber::LEFT_CTRL);
    client.frame.connection = super::Connection::None;
    assert_eq!(enters(&mut client, "hello"), said("hello\n", "]hello\n"));
}

// spec CSM-28.10: short names stand for characters, FTE's own and those of the game's files
#[test]
fn short_names_become_pictures() {
    let mut client = terminal_with(Spec {
        files: vec![
            (
                "data-by-emoji.json",
                "{\"\u{263a}\": {\"slug\": \"smile\"}, \"ab\": {\"slug\": \"two\"}}".into(),
            ),
            ("emoji.lst", b":x: \"(x)\"\n\n:y:\n".to_vec()),
        ],
        settings: &[("com_parseutf8", "1")],
        ..Spec::default()
    });
    client.types("/echo :rl: :smile: :two: :x: :y:");
    client.key(Going::Down, ENTER, 13);
    assert_eq!(client.commands(), "echo \u{e107} \u{263a} :two: (x) :y:\n");
}

// spec CSM-28.9: ctrl with C, V and X copy, paste and cut the line
#[test]
fn a_line_is_copied_and_pasted() {
    let mut client = terminal();
    client.types("/a ");
    client.holds(KeyNumber::LEFT_CTRL);
    client.types("vc");
    assert_eq!(client.typed(), "/a one;two");
    client.types("x");
    assert_eq!(client.typed(), "");
    let line = (Clipboard::Copied, b"/a one;two".to_vec());
    assert_eq!(client.program.take_asked().copied, [line.clone(), line]);
}
