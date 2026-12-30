// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, PF_SubConGetSet, PF_SubConPrintf, PF_SubConInput
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, Key_Console, Key_ConsoleRelease, Key_Init, Con_ExecuteLine, Cmd_IsCommand, CompleteCommand, Key_UpdateCompletionDesc

//! What a program does with the consoles of its client, and what the keys and the mouse do over
//! one (CSM-28).

use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_builtins::fte::funstring::Marks;
use qc_builtins::moment::Moment;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;
use qs_bytes::unicode::{Encoding, Markup, unicode_encode, utf8_decode};

use super::devices::Completions;
use super::frame::{Connection, Cover};
use super::side::Clipboard;
use super::videos::Video;
use crate::builtins::PARM3;
use crate::fteqw::consoles::{
    Align, Clicks, Console, ConsoleId, Consoles, Copied, Dragging, Extends, PrintRules,
};
use crate::fteqw::input_line::{DOWN, END, Edited, HOME, UP, with_pictures};
use crate::fteqw::keys::KeyNumber;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;
use crate::user_commands::atoi;

/// The room of the text of `con_printf`, less its NUL.
const LONGEST_PRINT: usize = 4095;

const TAB: KeyNumber = KeyNumber::new(9);
const SPACE: KeyNumber = KeyNumber::new(32);
const LEFT_BUTTON: KeyNumber = KeyNumber::new(178);
const RIGHT_BUTTON: KeyNumber = KeyNumber::new(179);
const TOUCH: KeyNumber = KeyNumber::new(295);
const TOUCH_SLIDE: KeyNumber = KeyNumber::new(296);
const TOUCH_TAP: KeyNumber = KeyNumber::new(297);
const TOUCH_LONG: KeyNumber = KeyNumber::new(298);
const BACK_QUOTE: KeyNumber = KeyNumber::new(96);
const NO_KEY: KeyNumber = KeyNumber::new(0);
/// Enter, on the keys, the number pad and a gamepad.
const ENTER: [KeyNumber; 3] = [KeyNumber::new(13), KeyNumber::new(169), KeyNumber::new(233)];
const PAGE_UP: [KeyNumber; 4] = [
    KeyNumber::new(142),
    KeyNumber::new(162),
    KeyNumber::new(184),
    KeyNumber::new(256),
];
const PAGE_DOWN: [KeyNumber; 4] = [
    KeyNumber::new(141),
    KeyNumber::new(168),
    KeyNumber::new(183),
    KeyNumber::new(257),
];
/// The two buttons of a gamepad that open a menu.
const MENU_BUTTONS: [KeyNumber; 2] = [KeyNumber::new(237), KeyNumber::new(239)];

/// `consolekeys`: the keys that a console takes, as the first and the last of each run.
const TAKEN: [(i32, i32); 12] = [
    (9, 9),
    (13, 13),
    (32, 95),
    (97, 125),
    (127, 127),
    (132, 144),
    (160, 163),
    (165, 169),
    (171, 171),
    (178, 268),
    (280, 282),
    (295, 295),
];

/// How many rows a page key and the wheel go, and with ctrl held.
const ROWS: f32 = 2.0;
const ROWS_WITH_CTRL: f32 = 8.0;

/// What `con_input` is told of, `CSIE_KEYDOWN` and the others that a console sees to.
const KEY_DOWN: i32 = 0;
const KEY_UP: i32 = 1;
const MOUSE_AT: i32 = 3;
const FOCUS: i32 = 5;

/// A text as the program's own flags are written.
fn flag(is_so: impl Into<i32>) -> Vec<u8> {
    is_so.into().to_string().into_bytes()
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one of the consoles.
    pub(super) fn consoles(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::SubConGetSet => self.con_getset(),
            Function::SubConPrintf => self.con_printf(),
            Function::SubConDraw => self.con_draw(),
            Function::SubConInput => self.con_input(),
            _ => return None,
        })
    }

    /// The console that the first parameter names.
    pub(super) fn console(&mut self) -> Result<Option<ConsoleId>, RunError> {
        let name = self.text(0)?;
        Ok(self.world().side().frame.consoles.named(&name))
    }

    /// `PF_SubConGetSet` (CSM-28.2).
    fn con_getset(&mut self) -> Result<(), RunError> {
        let id = self.console()?;
        let field = self.text(1)?;
        let value = if self.call().argc() > 2 {
            Some(self.text(2)?)
        } else {
            None
        };
        let mut world = self.world();
        let Some(id) = id else {
            return self.give_int(0);
        };
        let answer = world.console_field(id, &field, value.as_deref());
        match answer {
            Some(answer) => self.give_text(answer),
            None => self.give_int(0),
        }
    }

    /// `PF_SubConPrintf` (CSM-28.4).
    fn con_printf(&mut self) -> Result<(), RunError> {
        let (name, format) = (self.text(0)?, self.text(1)?);
        let mut text = self.read(|call| call.call().formatted(&format, 2))?;
        text.truncate(LONGEST_PRINT);
        let mut world = self.world();
        let rules = world.print_rules();
        let consoles = &mut world.side().frame.consoles;
        let id = consoles.named_or_new(&name);
        if let Some(console) = consoles.get_mut(id) {
            console.print(&text, &rules);
        }
        Ok(())
    }

    /// `PF_SubConInput` (CSM-28.6).
    fn con_input(&mut self) -> Result<(), RunError> {
        let id = self.console()?;
        let kind = self.int_of(1)?;
        let (a, b) = (self.number_of(2)?, self.number_of(PARM3)?);
        let Some(id) = id else {
            return self.give(0.0);
        };
        let key = KeyNumber::from_program(float_to_int(a));
        let character = float_to_int(b);
        let mut world = self.world();
        let taken = match kind {
            KEY_DOWN => {
                let told = world.side().told_key;
                // A program cannot type for the player.
                #[expect(clippy::float_cmp, reason = "spec CSM-28.6: the very key of the event")]
                let is_told = [a, b]
                    .iter()
                    .zip(told)
                    .all(|(asked, told)| *asked == 0.0 || *asked == told);
                is_told && world.console_key(id, key, character)?
            }
            KEY_UP => {
                world.console_release(id, key, character)?;
                false
            }
            MOUSE_AT => world.console_mouse(id, [a, b]),
            FOCUS if b >= 0.0 => {
                if let Some(console) = world.console_mut(id) {
                    console.has_keys = b != 0.0;
                }
                true
            }
            _ => false,
        };
        self.give(if taken { 1.0 } else { 0.0 })
    }
}

impl ServerCall<'_, '_, '_> {
    pub(super) fn console_mut(&mut self, id: ConsoleId) -> Option<&mut Console> {
        self.side().frame.consoles.get_mut(id)
    }

    /// `com_parseutf8`.
    pub(super) fn console_encoding(&self) -> Encoding {
        Encoding::from_setting(float_to_int(self.setting_named("com_parseutf8", 0.0)))
    }

    /// How a text is printed on a console now.
    fn print_rules(&self) -> PrintRules {
        /// The room for the time.
        const STAMP: usize = 64;
        const MOST_LINES: f32 = 1024.0;
        const STAMP_FORMAT: &str = "(%H:%M:%S) ";
        let engine = self.server.builtins.engine();
        let stamp = if float_to_int(self.setting_named("con_timestamps", 0.0)) == 0 {
            Vec::new()
        } else {
            let system = engine.fte.host.system();
            let time = system.now();
            let zone = system.zone(time);
            let format = engine.cvars.text("con_timeformat").unwrap_or(STAMP_FORMAT);
            Moment { time, zone }.strftime(format.as_bytes(), STAMP)
        };
        let most_lines = float_to_int(self.setting_named("con_maxlines", MOST_LINES));
        PrintRules {
            encoding: self.console_encoding(),
            most_lines: usize::try_from(most_lines).unwrap_or(0),
            stamp,
            align: Align::Left,
        }
    }

    /// The value of a console's `field`, `None` when there is no such field; then `value` is its
    /// new one.
    fn console_field(
        &mut self,
        id: ConsoleId,
        field: &[u8],
        value: Option<&[u8]>,
    ) -> Option<Vec<u8>> {
        let consoles = &mut self.side().frame.consoles;
        if field == b"next" {
            return Some(consoles.next(id)?.name().to_vec());
        }
        let console = consoles.get_mut(id)?;
        let number = value.map(atoi);
        Some(match field {
            b"title" => {
                let before = console.title().to_vec();
                if let Some(value) = value {
                    console.set_title(value);
                }
                before
            }
            b"name" => {
                let before = console.name().to_vec();
                console.set_name(value.unwrap_or_default());
                before
            }
            b"unseen" => {
                let before = console.unseen;
                console.unseen = number.unwrap_or(before);
                flag(before)
            }
            b"markup" => {
                let before = match console.marks {
                    Marks::Ignore => 0,
                    Marks::Read => 1,
                    Marks::Keep => 2,
                };
                match number {
                    Some(0) => console.marks = Marks::Ignore,
                    Some(2) => console.marks = Marks::Keep,
                    Some(_) => console.marks = Marks::Read,
                    None => {}
                }
                flag(before)
            }
            b"forceutf8" => {
                let before = console.is_utf8;
                console.is_utf8 = number.map_or(before, |number| number != 0);
                flag(before)
            }
            b"hidden" => {
                let before = console.is_hidden;
                console.is_hidden = number.map_or(before, |number| number != 0);
                flag(before)
            }
            b"clear" => {
                let is_clear = console.line_count() == 0;
                if number.is_some_and(|number| number != 0) {
                    console.clear();
                }
                flag(is_clear)
            }
            b"linecount" => {
                let lines = i32::try_from(console.line_count()).unwrap_or(i32::MAX);
                console.unseen = number.unwrap_or(console.unseen);
                flag(lines)
            }
            b"close" => {
                if number.is_some_and(|number| number != 0) {
                    let video = console.video.take();
                    consoles.close(id);
                    self.close_console_video(video);
                }
                flag(0)
            }
            b"backimage" | b"backvideomap" => {
                let before = console.video.as_ref().unwrap_or(&console.back_image);
                let before = before.clone();
                if let Some(value) = value {
                    self.set_console_back(id, field, value);
                }
                before
            }
            _ => return None,
        })
    }

    fn close_console_video(&mut self, video: Option<Vec<u8>>) {
        if let Some(video) = video {
            self.side().devices.get().close_video(&video);
        }
    }

    /// Gives a console the picture or the video `value` for its background.
    fn set_console_back(&mut self, id: ConsoleId, field: &[u8], value: &[u8]) {
        /// `MAX_QPATH`, less the NUL.
        const LONGEST: usize = 127;
        let Some(console) = self.console_mut(id) else {
            return;
        };
        let before = console.video.take();
        if field == b"backimage" {
            console.back_image = value.get(..LONGEST).unwrap_or(value).to_vec();
            self.close_console_video(before);
            return;
        }
        console.back_image.clear();
        let shader = [b"consolevid_", console.name()].concat();
        console.video = Some(shader.clone());
        self.close_console_video(before);
        self.side().devices.get().open_video(&shader, value);
    }

    /// The video behind a console.
    fn console_video(&mut self, id: ConsoleId) -> Option<Rc<dyn Video>> {
        let shader = self.console_mut(id)?.video.clone()?;
        self.side().devices.get().video(Some(&shader))
    }

    /// Whether the mouse is a program's to move over the console `id`: not when the client itself
    /// shows that console.
    pub(super) fn is_console_shown(&mut self, id: ConsoleId) -> bool {
        let frame = &self.side().frame;
        frame.covers.contains(&Cover::Console) && frame.consoles.current() == id
    }

    fn console_mouse(&mut self, id: ConsoleId, place: [f32; 2]) -> bool {
        if self.is_console_shown(id) {
            return false;
        }
        if let Some(console) = self.console_mut(id) {
            console.mouse = place;
        }
        true
    }

    /// Whether one of two keys is down.
    fn holds(&mut self, either: [KeyNumber; 2]) -> bool {
        let keys = &self.side().frame.keys;
        either.iter().any(|key| keys.is_down(*key))
    }

    fn holds_ctrl(&mut self) -> bool {
        self.holds([KeyNumber::LEFT_CTRL, KeyNumber::RIGHT_CTRL])
    }

    fn holds_shift(&mut self) -> bool {
        self.holds([KeyNumber::LEFT_SHIFT, KeyNumber::RIGHT_SHIFT])
    }

    /// `Key_Console`: a key goes down over a console; whether the console takes it.
    fn console_key(
        &mut self,
        id: ConsoleId,
        pressed: KeyNumber,
        character: i32,
    ) -> Result<bool, RunError> {
        const POINTERS: [KeyNumber; 5] = [
            TOUCH_TAP,
            TOUCH_SLIDE,
            TOUCH_LONG,
            LEFT_BUTTON,
            RIGHT_BUTTON,
        ];
        let typed = u8::try_from(character).unwrap_or(0);
        // The number pad gives both a digit and what else the key is.
        let is_digit = typed.is_ascii_digit() || typed == b'.' || pressed.number() < 0;
        let key = if is_digit { NO_KEY } else { pressed };
        let (ctrl, shift) = (self.holds_ctrl(), self.holds_shift());
        if key == TAB && ctrl && shift {
            self.side().frame.consoles.cycle();
            return Ok(true);
        }
        if MENU_BUTTONS.contains(&key) {
            return Ok(true);
        }
        if POINTERS.contains(&key) && self.console_button(id, key, (pressed, character)) {
            return Ok(true);
        }
        if key == TOUCH {
            return Ok(true);
        }
        let rows = if ctrl { ROWS_WITH_CTRL } else { ROWS };
        let is_main = self.side().frame.consoles.is_main(id);
        let Some(console) = self.console_mut(id) else {
            return Ok(false);
        };
        let has_moved = PAGE_UP.contains(&key) && console.scroll_up(rows)
            || PAGE_DOWN.contains(&key) && console.scroll_down(rows)
            || ctrl && HOME.contains(&key) && console.show_oldest()
            || ctrl && END.contains(&key) && console.show_newest();
        if has_moved {
            return Ok(true);
        }
        if is_main {
            return self.type_key(id, key, (pressed, character));
        }
        // No other console has a line to type.
        let video = self.console_video(id);
        if let Some(video) = &video {
            video.key(pressed, character, KEY_DOWN);
        }
        Ok(video.is_some())
    }

    /// A button of the mouse goes down over a console; whether that is all that it does.
    fn console_button(
        &mut self,
        id: ConsoleId,
        key: KeyNumber,
        (pressed, character): (KeyNumber, i32),
    ) -> bool {
        /// How near the right edge the mouse moves the text.
        const EDGE: f32 = 8.0;
        let shift = self.holds_shift();
        let video = self.console_video(id);
        let encoding = self.console_encoding();
        let side = self.side();
        let now = side.frame.now;
        let [width, _] = side.frame.screen.size;
        let is_main = side.frame.consoles.is_main(id);
        let Some(console) = side.frame.consoles.get_mut(id) else {
            return true;
        };
        if key == RIGHT_BUTTON {
            console.keeps_selection = false;
            console.start_scroll(Dragging::ScrollRight);
            return true;
        }
        if let Some(video) = video {
            console.start_scroll(Dragging::Nothing);
            video.key(pressed, character, KEY_DOWN);
            return true;
        }
        let [across, _] = console.mouse;
        if key == TOUCH_SLIDE || across > width - EDGE {
            let has_text = console.line_count() > 0 || is_main;
            console.start_scroll(if has_text {
                Dragging::Scroll
            } else {
                Dragging::Nothing
            });
            return has_text;
        }
        let extends = if shift { Extends::Yes } else { Extends::No };
        match console.start_selection(now, extends) {
            Clicks::One => {}
            Clicks::Two => {
                if let Some(text) = console.copy(Copied::Plain, encoding) {
                    side.asked.copied.push((Clipboard::Selected, text));
                }
            }
        }
        true
    }

    /// `Key_ConsoleRelease`: a key comes up over a console.
    fn console_release(
        &mut self,
        id: ConsoleId,
        key: KeyNumber,
        character: i32,
    ) -> Result<(), RunError> {
        let encoding = self.console_encoding();
        let shift = self.side().frame.keys.is_down(KeyNumber::LEFT_SHIFT);
        let now = self.side().frame.now;
        let Some(console) = self.console_mut(id) else {
            return Ok(());
        };
        let is_left = key == LEFT_BUTTON;
        match console.dragging {
            Dragging::Select if is_left || key == TOUCH_TAP => {
                console.end_selection(now);
                return Ok(());
            }
            Dragging::Scroll if is_left || key == TOUCH_SLIDE => {
                console.dragging = Dragging::Nothing;
                let clicked = console
                    .is_still()
                    .then(|| console.copy(Copied::Marked, encoding));
                console.set_footer(b"", encoding);
                if let Some(text) = clicked.flatten() {
                    if shift {
                        self.type_word(&text);
                    } else {
                        self.follow_link(id, &text)?;
                    }
                }
            }
            // The next drawing sees to these.
            Dragging::Selected | Dragging::Tapped => {}
            Dragging::Select | Dragging::Scroll | Dragging::ScrollRight | Dragging::Nothing => {
                console.dragging = Dragging::Nothing;
            }
        }
        if let Some(video) = self.console_video(id) {
            video.key(key, character, KEY_UP);
        }
        Ok(())
    }

    /// Types a word of the text, without the full stops and the quotes around it.
    fn type_word(&mut self, text: &[u8]) {
        let mut word = text;
        while let [rest @ .., b'.'] = word
            && !rest.is_empty()
        {
            word = rest;
        }
        while let [b'"', rest @ .., b'"'] = word
            && !rest.is_empty()
        {
            word = rest;
        }
        self.side().frame.consoles.input.insert(word);
    }

    /// `Key_Console` of a console where the player types commands (CSM-28.8).
    fn type_key(
        &mut self,
        id: ConsoleId,
        key: KeyNumber,
        (pressed, character): (KeyNumber, i32),
    ) -> Result<bool, RunError> {
        let (ctrl, shift) = (self.holds_ctrl(), self.holds_shift());
        if ENTER.contains(&key) {
            self.enter_line(id);
            return Ok(true);
        }
        if key == SPACE && ctrl {
            let line = self.typed_command();
            if !self.completions(&line).found.is_empty() {
                self.complete_line(Completing::Whole, Turning::On);
                return Ok(true);
            }
        }
        if key == TAB {
            let turning = if shift { Turning::Back } else { Turning::On };
            self.complete_line(ctrl.into(), turning);
            return Ok(true);
        }
        let input = &mut self.side().frame.consoles.input;
        if UP.contains(&key) {
            input.look_back();
            return Ok(true);
        }
        if DOWN.contains(&key) {
            input.look_forward();
            return Ok(true);
        }
        let number = pressed.number();
        let is_taken = pressed == NO_KEY
            || TAKEN
                .iter()
                .any(|(first, last)| (*first..=*last).contains(&number));
        if !is_taken && (pressed != BACK_QUOTE || input.cursor() == 0) {
            return Ok(false);
        }
        self.edit_line(id, key, character);
        Ok(true)
    }

    /// The typed text without the `/` that may stand before a command.
    fn typed_command(&mut self) -> Vec<u8> {
        let text = self.side().frame.consoles.input.text();
        text.strip_prefix(b"/").unwrap_or(text).to_vec()
    }

    pub(super) fn completions(&mut self, line: &[u8]) -> Completions {
        self.side().devices.get().completions(line)
    }

    /// `Cmd_IsCommand`: whether the first word of a line is a command or a setting.
    pub(super) fn is_command(&mut self, line: &[u8]) -> bool {
        const LONGEST_WORD: usize = 127;
        let is_end = |byte: &u8| *byte <= b' ' || *byte == b';';
        let word = line.split(is_end).next().unwrap_or_default();
        let word = word.get(..LONGEST_WORD).unwrap_or(word);
        let found = self.completions(word).found;
        found.iter().any(|completion| completion.text == word)
    }

    /// `Con_Footerf` below the console that the client shows.
    fn remark(&mut self, text: &[u8]) {
        let encoding = self.console_encoding();
        let consoles = &mut self.side().frame.consoles;
        let shown = consoles.current();
        if let Some(console) = consoles.get_mut(shown) {
            console.set_footer(text, encoding);
        }
    }

    /// A key that changes the line.
    fn edit_line(&mut self, id: ConsoleId, key: KeyNumber, character: i32) {
        let encoding = self.console_encoding();
        let matched = self.side().frame.consoles.input.matched;
        let guess = matched.checked_sub(1).and_then(|place| {
            let line = self.typed_command();
            let found = self.completions(&line).found;
            found.into_iter().nth(place).map(|guess| guess.text)
        });
        let side = self.side();
        let frame = &mut side.frame;
        let Consoles { input, .. } = &mut frame.consoles;
        let edited = input.edit((key, character.cast_unsigned()), &frame.keys, encoding);
        match edited {
            Edited::Taken => {}
            Edited::Deleted => {
                if matched != 0 {
                    input.matched = usize::from(!input.text().is_empty());
                    self.remark(b"");
                }
            }
            Edited::Copy => {
                let console = frame.consoles.get(id);
                let selected = console.filter(|console| console.keeps_selection);
                let text = match selected {
                    Some(console) => console.copy(Copied::Plain, encoding),
                    None => Some(frame.consoles.input.text().to_vec()),
                };
                let copied = text.map(|text| (Clipboard::Copied, text));
                side.asked.copied.extend(copied);
            }
            Edited::Cut(text) => side.asked.copied.push((Clipboard::Copied, text)),
            Edited::Paste(from) => {
                let text = side.devices.get().copied_text(from);
                input.insert(&text.unwrap_or_default());
            }
        }
        if matched == 0 {
            return;
        }
        // The command that was meant stays the one that is meant.
        let input = &self.side().frame.consoles.input;
        let matched = if input.cursor() == 0 {
            0
        } else if let Some(guess) = guess {
            let line = self.typed_command();
            let found = self.completions(&line).found;
            let same = found.iter().rposition(|found| found.text == guess);
            same.map_or_else(|| found.len().min(1), |place| place.saturating_add(1))
        } else {
            input.matched
        };
        self.side().frame.consoles.input.matched = matched;
    }

    /// The line is entered (CSM-28.10).
    fn enter_line(&mut self, id: ConsoleId) {
        let shift = self.holds_shift();
        let alt = self.holds([KeyNumber::LEFT_ALT, KeyNumber::RIGHT_ALT]);
        let text = self.side().frame.consoles.input.text().to_vec();
        let text = with_pictures(&text, &self.short_names());
        if alt {
            self.add_commands(b"\nvid_toggle\n");
        }
        let matched = self.side().frame.consoles.input.matched;
        if matched != 0 && !text.contains(&b' ') || shift {
            let line = text.strip_prefix(b"/").unwrap_or(&text);
            // Without a chosen one, what they all start with will do.
            let completions = self.completions(line);
            let can_be = match matched.checked_sub(1) {
                Some(place) => completions.found.len() > place,
                None => completions.common.is_some(),
            };
            if (shift || !self.is_command(line)) && can_be {
                self.complete_line(Completing::Whole, Turning::On);
                return;
            }
            let encoding = self.console_encoding();
            if let Some(console) = self.console_mut(id) {
                console.set_footer(b"", encoding);
            }
            self.side().frame.consoles.input.matched = 0;
        }
        self.run_typed(id, &text);
        self.side().frame.consoles.input.enter();
    }

    /// `Cbuf_AddText`.
    pub(super) fn add_commands(&mut self, text: &[u8]) {
        let engine = self.server.builtins.engine_mut();
        if engine.append_command(text).is_err() {
            engine.fte.print(b"Cbuf_AddText: overflow\n");
        }
    }

    /// `cl_chatmode`: what a line without a `/` is.
    pub(super) fn chat_mode(&self) -> i32 {
        const KNOWN_COMMANDS_RUN: f32 = 2.0;
        float_to_int(self.setting_named("cl_chatmode", KNOWN_COMMANDS_RUN))
    }

    /// `Con_ExecuteLine`: a line is a command, or a message for the other players.
    fn run_typed(&mut self, id: ConsoleId, line: &[u8]) {
        /// The mode in which a line that starts with no command is a message.
        const BY_ITS_WORDS: i32 = 2;
        let encoding = self.console_encoding();
        let line = match encoding {
            Encoding::Quake | Encoding::Latin => without_utf8(line, encoding),
            Encoding::Utf8 | Encoding::Utf8Forced => line.to_vec(),
        };
        if let Some(console) = self.console_mut(id) {
            console.set_footer(b"", encoding);
        }
        let mode = self.chat_mode();
        let is_connected = self.side().frame.connection == Connection::Active;
        let keys = &self.side().frame.keys;
        let ctrl = keys.is_down(KeyNumber::LEFT_CTRL);
        let shift = keys.is_down(KeyNumber::LEFT_SHIFT);
        let has_chat = is_connected && mode == BY_ITS_WORDS;
        let is_indented = line.starts_with(b" ");
        let spaces = line.iter().take_while(|byte| **byte == b' ').count();
        let line = line.get(spaces..).unwrap_or_default();
        let to_all: &[u8] = b"say ";
        let speech = if ctrl { b"say_team " } else { to_all };
        let is_said = if has_chat && (ctrl || shift || is_indented) {
            true
        } else if matches!(line.first(), None | Some(b'\\' | b'/'))
            || mode == BY_ITS_WORDS && self.is_command(line)
        {
            false
        } else {
            mode == 1 || has_chat && !line.starts_with(to_all)
        };
        let command = if is_said {
            [speech, line, b"\n"].concat()
        } else {
            let line = line
                .strip_prefix(b"\\")
                .or_else(|| line.strip_prefix(b"/"))
                .unwrap_or(line);
            [line, b"\n"].concat()
        };
        self.add_commands(&command);
        if !is_said || self.setting_named("con_echochat", 0.0) != 0.0 {
            let echo = [b"]", line, b"\n"].concat();
            self.server.builtins.engine_mut().fte.print(&echo);
        }
    }

    /// `CompleteCommand`: writes more of the command that the line may become (CSM-28.11).
    fn complete_line(&mut self, completing: Completing, turning: Turning) {
        let slash: &[u8] = if self.chat_mode() == 0 { b"" } else { b"/" };
        let text = self.side().frame.consoles.input.text().to_vec();
        if text.is_empty() {
            return;
        }
        let start = command_of(&text);
        let completions = self.completions(start);
        let matched = self.side().frame.consoles.input.matched;
        let whole = match completing {
            Completing::Whole => completions.found.get(matched.saturating_sub(1)),
            Completing::Common if completions.found.len() == 1 && completions.more == 0 => {
                completions.found.first()
            }
            Completing::Common => None,
        };
        if let Some(whole) = whole {
            if whole.written().len() < start.len() {
                return;
            }
            self.write_command(slash, whole.written());
            let line = self.typed_command();
            let after = self.completions(&line).found;
            let input = &mut self.side().frame.consoles.input;
            if after.len() == 1 {
                input.insert(b" ");
            }
            input.matched = input.matched.max(1);
            let about = after.first().and_then(|first| {
                let description = first.description.as_ref()?;
                Some([first.written(), b": ", description].concat())
            });
            self.remark(&about.unwrap_or_default());
            return;
        }
        if let Some(common) = &completions.common
            && text.strip_prefix(b"/") != Some(common)
        {
            self.write_command(slash, common);
        }
        let count = completions.found.len();
        let input = &mut self.side().frame.consoles.input;
        input.matched = match turning {
            Turning::On => input.matched.saturating_add(1),
            Turning::Back => match input.matched {
                0 => count.saturating_sub(1),
                1 => count,
                matched => matched.saturating_sub(1),
            },
        };
        self.describe_match();
    }

    fn write_command(&mut self, slash: &[u8], command: &[u8]) {
        let input = &mut self.side().frame.consoles.input;
        input.clear();
        input.insert(slash);
        input.insert(command);
    }

    /// `Key_UpdateCompletionDesc`: says below the text what the chosen command does.
    pub(super) fn describe_match(&mut self) {
        let text = self.side().frame.consoles.input.text().to_vec();
        let completions = self.completions(command_of(&text));
        let input = &mut self.side().frame.consoles.input;
        if input.matched == 0 || input.matched > completions.found.len() {
            input.matched = 1;
        }
        let place = input.matched.saturating_sub(1);
        let about = completions.found.get(place).and_then(|found| {
            let name = found.written();
            let cvars = &self.server.builtins.engine().cvars;
            let value = core::str::from_utf8(name)
                .ok()
                .and_then(|name| cvars.text(name));
            let description = found.description.as_deref();
            match (value, description) {
                (Some(value), Some(text)) => {
                    Some([name, b" ", value.as_bytes(), b"\n", text].concat())
                }
                (Some(value), None) => Some([name, b" ", value.as_bytes()].concat()),
                (None, Some(text)) => Some([name, b": ", text].concat()),
                (None, None) => None,
            }
        });
        self.remark(&about.unwrap_or_default());
    }
}

/// How much of a command is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Completing {
    /// What all that are possible start with.
    Common,
    /// All of the chosen one, as with ctrl held.
    Whole,
}

impl From<bool> for Completing {
    fn from(with_ctrl: bool) -> Self {
        if with_ctrl { Self::Whole } else { Self::Common }
    }
}

/// Which of the possible commands is chosen next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turning {
    On,
    Back,
}

/// The text of a line from its command on, after a `/` and a space or two.
fn command_of(line: &[u8]) -> &[u8] {
    let skip = |text: &'_ [u8], these: &[u8]| match text {
        [first, ..] if these.contains(first) => 1,
        _ => 0,
    };
    let mut rest = line;
    for these in [&b" \t"[..], b"\\/", b" \t"] {
        rest = rest.get(skip(rest, these)..).unwrap_or_default();
    }
    rest
}

/// A typed line, which is UTF-8, in the encoding that the game has.
fn without_utf8(line: &[u8], encoding: Encoding) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let (code, length, _) = utf8_decode(rest);
        out.extend(unicode_encode(code, usize::MAX, encoding, Markup::On).unwrap_or_default());
        rest = rest.get(length..).unwrap_or_default();
    }
    out
}
