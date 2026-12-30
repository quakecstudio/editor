// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/keys.c, Key_DefaultLinkClicked, Key_HandleConsoleLink, Key_LoadEmojiList

//! What a link of a console does (CSM-28.12), and the short names of pictures (CSM-28.10).

use std::rc::Rc;

use qc_builtins::fte::info::value_for_key;
use qc_builtins::fte::parse::{Escapes, Words};
use qc_vm::RunError;
use qs_bytes::json::Json;
use qs_bytes::unicode::{utf8_decode, utf8_encode};
use qs_units::Vec3;

use super::events::Event;
use super::frame::{Connection, Heard, Hosting, Part, Playback};
use super::sounds::ClientSound;
use crate::fteqw::consoles::ConsoleId;
use crate::server::ServerCall;
use crate::user_commands::atoi;
use qc_progs::Game;

/// The names, each with the text that it stands for.
pub(super) type ShortNames = Rc<[(Vec<u8>, Vec<u8>)]>;

/// The names that FTE has itself: each run of them is for characters that follow each other.
const RUNS: [(u32, &[&str]); 5] = [
    (0xe102, &["sg", "ssg", "ng", "sng", "gl", "rl", "lg"]),
    (0xe112, &["sg2", "ssg2", "ng2", "sng2", "gl2", "rl2", "lg2"]),
    (
        0xe120,
        &["shells", "nails", "rocket", "cells", "ga", "ya", "ra"],
    ),
    (
        0xe130,
        &[
            "key1", "key2", "ring", "pent", "suit", "quad", "sigil1", "sigil2", "sigil3", "sigil4",
        ],
    ),
    (
        0xe140,
        &[
            "face1",
            "face_p1",
            "face2",
            "face_p2",
            "face3",
            "face_p3",
            "face4",
            "face_p4",
            "face5",
            "face_p5",
            "face_invis",
            "face_invul2",
            "face_inv2",
            "face_quad",
        ],
    ),
];
/// The longest name and the longest text for it, in a file.
const LONGEST_WORD: usize = 63;

/// What a link does with the value of one of its keys.
#[derive(Clone, Copy)]
enum Action {
    /// Runs a command with it, at each `%`.
    Run(&'static str),
    Type,
    Say,
    Play,
    Describe,
}

/// The keys that a link may have. The first one that has a value is the one that counts.
const ACTIONS: [(&[u8], Action); 19] = [
    (b"menu", Action::Run("menu_cmd conlink %")),
    (b"connect", Action::Run("connect \"%\"")),
    (b"join", Action::Run("join \"%\"")),
    (b"observe", Action::Run("observe \"%\"")),
    (b"qtv", Action::Run("qtvplay \"%\"")),
    (b"demo", Action::Run("playdemo \"%\"")),
    (b"map", Action::Run("map \"%\"")),
    (b"modelviewer", Action::Run("modelviewer \"%\"")),
    (b"type", Action::Type),
    (b"cmd", Action::Run("cmd %")),
    (b"say", Action::Run("say %")),
    (b"echo", Action::Say),
    (b"dir", Action::Run("echo Contents of %:\ndir \"%\"")),
    (b"edit", Action::Run("edit \"%\"")),
    (b"ssv", Action::Run("ssv \"%\"")),
    (b"ice", Action::Run("net_ice_show \"%\"")),
    (b"impulse", Action::Run("impulse %")),
    (b"film", Action::Run("playfilm \"%\"")),
    (b"playaudio", Action::Play),
];

/// The text and the keys of a link, `^[text\key\value^]`.
fn parts_of(link: &[u8]) -> Option<(&[u8], &[u8])> {
    let inside = link.strip_prefix(b"^[")?;
    let past = |mut at: usize, stops: &dyn Fn(&[u8]) -> bool| loop {
        let rest = inside.get(at..).filter(|rest| !rest.is_empty())?;
        if stops(rest) {
            return Some(at);
        }
        at = at.saturating_add(if rest.starts_with(b"^^") { 2 } else { 1 });
    };
    let is_end = |rest: &[u8]| rest.starts_with(b"^]");
    let keys = past(0, &|rest| is_end(rest) || rest.starts_with(b"\\"))?;
    let end = past(keys, &is_end)?;
    Some((inside.get(..keys)?, inside.get(keys..end)?))
}

impl ServerCall<'_, '_, '_> {
    /// `Key_LoadEmojiList`: the short names of pictures, FTE's own and those of the game's files.
    pub(super) fn short_names(&mut self) -> ShortNames {
        if let Some(names) = &self.side().short_names {
            return Rc::clone(names);
        }
        let own = RUNS.iter().flat_map(|(first, names)| {
            (*first..).zip(*names).map(|(code, name)| {
                let name = format!(":{name}:").into_bytes();
                (name, utf8_encode(code))
            })
        });
        let mut all: Vec<_> = own.collect();
        let system = self.server.builtins.engine().fte.host.system();
        let json = system.read(b"data-by-emoji.json");
        let listed = json.and_then(|json| Json::parse(&json));
        for emoji in listed.map_or_else(Vec::new, |listed| listed.children) {
            let (_, length, _) = utf8_decode(&emoji.name);
            if let Some(slug) = emoji.child(b"slug")
                && length == emoji.name.len()
            {
                let mut name = [b":", &*slug.text()].concat();
                name.truncate(LONGEST_WORD.saturating_sub(1));
                name.push(b':');
                all.push((name, emoji.name));
            }
        }
        let list = system.read(b"emoji.lst").unwrap_or_default();
        for line in list.split(|byte| *byte == b'\n') {
            let name = Words::Console.next(line, 0, Escapes::None);
            let Some((name, at)) = name.filter(|(name, _)| !name.is_empty()) else {
                continue;
            };
            let text = Words::Console.next(line, at, Escapes::None);
            if let Some((text, _)) = text.filter(|(text, _)| !text.is_empty()) {
                all.push((name, text));
            }
        }
        let names = ShortNames::from(all);
        self.side().short_names = Some(Rc::clone(&names));
        names
    }

    /// `Key_HandleConsoleLink`: the player chose `link` in the console `id`.
    pub(super) fn follow_link(&mut self, id: ConsoleId, link: &[u8]) -> Result<(), RunError> {
        let Some((text, about)) = parts_of(link) else {
            return Ok(());
        };
        if !self.tell_of(Event::Link { text, about })? {
            self.follow_plain_link(id, text, about);
        }
        Ok(())
    }

    /// `Key_DefaultLinkClicked`: what the engine itself does.
    fn follow_plain_link(&mut self, id: ConsoleId, text: &[u8], about: &[u8]) {
        let player = value_for_key(about, b"player");
        if !player.is_empty() {
            let place = usize::try_from(atoi(&player)).unwrap_or(usize::MAX);
            let action = value_for_key(about, b"action");
            self.follow_player(id, place, &action);
            return;
        }
        for (key, action) in ACTIONS {
            let value = value_for_key(about, key);
            // A value cannot bring in a command of its own.
            let is_one = !value.iter().any(|byte| matches!(byte, b';' | b'\n'));
            if !value.is_empty() && self.act(id, action, (&value, is_one.into())) {
                return;
            }
        }
        let description = value_for_key(about, b"desc");
        if !description.is_empty() {
            self.act(id, Action::Describe, (&description, Lines::One));
            return;
        }
        // A link that is only a command is one to type.
        let text = match text {
            [b'^', b'0'..=b'9', rest @ ..] => rest,
            _ => text,
        };
        if let Some(command) = text.strip_prefix(b"/") {
            let typed = if self.chat_mode() == 0 { command } else { text };
            let input = &mut self.side().frame.consoles.input;
            input.clear();
            input.insert(typed);
            self.describe_match();
        }
    }

    /// Does `action` with `value`; `false` when it takes no such value.
    fn act(&mut self, id: ConsoleId, action: Action, (value, lines): (&[u8], Lines)) -> bool {
        match (action, lines) {
            (Action::Run(_) | Action::Play, Lines::Several) => return false,
            (Action::Run(command), Lines::One) => {
                let command = command.as_bytes().split(|byte| *byte == b'%');
                let command = command.collect::<Vec<_>>().join(value);
                self.add_commands(&[b"\n", &*command, b"\n"].concat());
            }
            (Action::Play, Lines::One) => {
                /// `CF_NOSPACIALISE`, and the entity's channel.
                const IN_BOTH_EARS: i32 = 4;
                const CHANNEL: i32 = 0x7fff_fffe;
                self.play_sound(ClientSound {
                    channel: CHANNEL,
                    place: None,
                    attenuation: 0.0,
                    flags: IN_BOTH_EARS,
                    ..ClientSound::at(Vec3::ZERO, value)
                });
            }
            (Action::Type, _) => self.side().frame.consoles.input.replace(value),
            (Action::Say, _) => self.con_line(value),
            (Action::Describe, _) => {
                let encoding = self.console_encoding();
                if let Some(console) = self.console_mut(id) {
                    console.set_footer(value, encoding);
                }
            }
        }
        true
    }

    /// Prints a line on the main console.
    fn con_line(&mut self, text: &[u8]) {
        let engine = self.server.builtins.engine_mut();
        engine.fte.print(&[text, b"\n"].concat());
    }

    /// A link that names a player.
    fn follow_player(&mut self, id: ConsoleId, place: usize, action: &[u8]) {
        let players = &self.side().frame.players;
        let player = players.get(place).filter(|player| !player.name.is_empty());
        let Some(name) = player.map(|player| player.name.clone()) else {
            return;
        };
        let is_here = self.side().frame.hosting != Hosting::Elsewhere;
        match action {
            b"" => self.describe_player(id, place),
            b"mute" | b"ignore" => self.stop_hearing(place, action),
            b"spec" => self.watch_player(&name),
            b"kick" if is_here => {
                self.add_commands(format!("\nclientkick {place}\n").as_bytes());
            }
            b"kick" => self.add_commands(&[b"\nrcon kick ", &*name, b"\n"].concat()),
            b"ban" => {
                let command: &[u8] = if is_here {
                    b"\nbanname "
                } else {
                    b"\nrcon banname "
                };
                self.add_commands(&[command, &name, b" QuickBan\n"].concat());
            }
            _ => {}
        }
    }

    /// Lets through what a player says no more, or again.
    fn stop_hearing(&mut self, place: usize, action: &[u8]) {
        let Some(player) = self.side().frame.players.get_mut(place) else {
            return;
        };
        let said = if action == b"mute" {
            player.voice = player.voice.other();
            match player.voice {
                Heard::Ignored => "muted",
                Heard::Yes => "unmuted",
            }
        } else {
            player.words = player.words.other();
            player.voice = player.words;
            match player.words {
                Heard::Ignored => "ignored",
                Heard::Yes => "unignored",
            }
        };
        let link = player_link(&player.name, place);
        self.con_line(&[&*link, b" ", said.as_bytes()].concat());
    }

    /// `Cam_TrackPlayer`, which the command `track` is.
    fn watch_player(&mut self, name: &[u8]) {
        let frame = &self.side().frame;
        let own = frame.seats.first().map(|seat| seat.player);
        let own = own.and_then(|own| frame.players.get(own));
        if frame.connection != Connection::Active {
            self.con_line(b"Not connected.");
        } else if own.is_none_or(|own| own.part == Part::Playing) {
            self.con_line(b"Not spectating.");
        } else {
            self.add_commands(&[b"\ntrack \"", name, b"\"\n"].concat());
        }
    }

    /// Whether the server lets the player cheat, `cls.allow_cheats`.
    fn lets_cheat(&mut self) -> bool {
        let hosting = self.side().frame.hosting;
        match hosting {
            Hosting::Alone => true,
            Hosting::Shared if self.is_on("sv_cheats") => true,
            Hosting::Shared | Hosting::Elsewhere => {
                self.key_of_server(b"*cheats").eq_ignore_ascii_case(b"on")
            }
        }
    }

    /// Says below the text who a player is, with links for what can be done about them.
    fn describe_player(&mut self, id: ConsoleId, place: usize) {
        let has_rcon = {
            let cvars = &self.server.builtins.engine().cvars;
            cvars
                .text("rcon_password")
                .is_some_and(|text| !text.is_empty())
        };
        let frame = &self.side().frame;
        let Some(player) = frame.players.get(place) else {
            return;
        };
        let link = player_link(&player.name, place);
        let numbers = format!(": {}f {}ms", player.frags, player.ping);
        let mut about = [b"^m#^m ", &*link, numbers.as_bytes()].concat();
        let mut add = |text: String| about.extend_from_slice(text.as_bytes());
        let seat = frame.seats.iter().position(|seat| seat.player == place);
        let first = frame.seats.first().map(|seat| seat.player);
        let own = first.and_then(|first| frame.players.get(first));
        let is_watching = own.is_some_and(|own| own.part == Part::Watching);
        let (hosting, playback) = (frame.hosting, frame.playback);
        if let Some(seat) = seat {
            if seat == 0 && !is_watching && playback == Playback::Live {
                add(" ^[Suicide\\cmd\\kill^]".to_owned());
                if hosting == Hosting::Elsewhere {
                    add(" ^[Disconnect\\cmd\\disconnect^]".to_owned());
                }
                if self.lets_cheat() {
                    for (name, command) in [("Noclip", "noclip"), ("Fly", "fly"), ("God", "god")] {
                        add(format!(" ^[{name}\\cmd\\{command}^]"));
                    }
                    add(" ^[Give\\impulse\\9^]".to_owned());
                }
            }
        } else {
            let ignored = if player.words == Heard::Ignored {
                "Uni"
            } else {
                "I"
            };
            let muted = if player.voice == Heard::Ignored {
                "Unm"
            } else {
                "M"
            };
            let mut links = Vec::new();
            if !player.address.is_empty() {
                links.extend([b"\n", &*player.address].concat());
            }
            if is_watching || playback == Playback::MultiView {
                links.extend(format!(" ^[Spectate\\player\\{place}\\action\\spec^]").into_bytes());
            } else {
                links.extend(self.team_link(first, place));
            }
            about.extend(links);
            let mut add = |text: String| about.extend_from_slice(text.as_bytes());
            add(format!(
                " ^[{ignored}gnore\\player\\{place}\\action\\ignore^]"
            ));
            add(format!(" ^[{muted}ute\\player\\{place}\\action\\mute^]"));
            if playback == Playback::Live && (has_rcon || hosting != Hosting::Elsewhere) {
                add(format!(" ^[Kick\\player\\{place}\\action\\kick^]"));
                add(format!(" ^[Ban\\player\\{place}\\action\\ban^]"));
            }
        }
        self.act(id, Action::Describe, (&about, Lines::One));
    }

    /// A link to join the team of another player, when that is another team.
    fn team_link(&mut self, own: Option<usize>, other: usize) -> Vec<u8> {
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => return Vec::new(),
        }
        let own = own.map_or_else(Vec::new, |own| self.key_of_player(own, b"team"));
        let team = self.key_of_player(other, b"team");
        if own == team {
            return Vec::new();
        }
        [
            b" ^[[Join Team ",
            &*team,
            b"]\\cmd\\setinfo team ",
            &team,
            b"^]",
        ]
        .concat()
    }
}

/// Whether a value is more than one command.
#[derive(Clone, Copy)]
enum Lines {
    One,
    Several,
}

impl From<bool> for Lines {
    fn from(is_one: bool) -> Self {
        if is_one { Self::One } else { Self::Several }
    }
}

fn player_link(name: &[u8], place: usize) -> Vec<u8> {
    [b"^[", name, format!("\\player\\{place}^]").as_bytes()].concat()
}
