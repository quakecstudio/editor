// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cmd.c, Cbuf_ExecuteLevel, Cmd_TokenizeString, Cmd_Exec_f, Cmd_Echo_f, Cmd_set_f, Cmd_toggle_f, Cmd_Vstr_f, Cvar_Inc_f, replacementq1binds
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cvar.c, Cvar_Reset_f

//! FTE's console commands for the files and the settings that a game starts with (FTEBI-53).

use core::fmt;
use std::collections::BTreeMap;

use qc_builtins::engine_state::{Access, Cvars, EngineState};
use qc_builtins::fte::written;
use qc_progs::Progs;
use qs_bsp::block_checksum;

use super::ConsoleKind;
use crate::spawn::c_atof;
use crate::user_commands::{MAX_ARGS, Words};
use crate::world::World;

/// The commands that FTE's console has and id's has not, in `strcmp` order.
pub(super) const COMMANDS: [&str; 16] = [
    "cvar_lockdefaults",
    "cvar_purgedefaults",
    "cvarreset",
    "exec",
    "fraglogfile",
    "inc",
    "localinfo",
    "serverinfo",
    "serverinfoblob",
    "set",
    "set_tp",
    "seta",
    "setfl",
    "sv_gamedir",
    "toggle",
    "vstr",
];

/// The settings of a console that has its own, by name.
type OwnSettings = BTreeMap<String, String>;

/// The file of a game's own keys and settings.
const DEFAULTS: &str = "default.cfg";

/// Quake's own `default.cfg`: how many bytes it has, and their sum.
const QUAKES: (usize, u32) = (1914, 0x2d7b_72b9);

/// Hexen II's.
const HEXEN2S: (usize, u32) = (1875, 0x27b4_d813);

/// The keys FTE has in place of Quake's own.
const QUAKE_KEYS: &[u8] = b"\
unbindall
bind ` toggleconsole
bind w +forward
bind s +back
bind a +moveleft
bind d +moveright
bind MOUSE1 +attack
bind MOUSE2 +jump
bind SPACE +jump
bind v +voip
bind t messagemode2
bind y messagemode
bind TAB +showscores
bind e +moveup
bind c +movedown
bind MWHEELUP impulse 12
bind MWHEELDOWN impulse 10
bind UPARROW +forward
bind DOWNARROW +back
bind LEFTARROW +left
bind RIGHTARROW +right
bind LCTRL +attack
bind RCTRL +attack
bind LALT +strafe
bind RALT +strafe
bind LSHIFT +speed
bind RSHIFT +speed
bind = sizeup
bind - sizedown
bind 1 impulse 1
bind 2 impulse 2
bind 3 impulse 3
bind 4 impulse 4
bind 5 impulse 5
bind 6 impulse 6
bind 7 impulse 7
bind 8 impulse 8
bind F2 menu_save
bind F3 menu_load
bind F4 menu_options
bind F5 menu_multiplayer
bind F6 save quick
bind F9 load quick
bind F10 menu_quit
bind F12 screenshot
bind volup \"if $volume < 0.9 then inc volume 0.1 else if $volume < 1.0 then set volume 1\"
bind voldown \"inc volume -0.1; if $volume < 0 then set volume 0\"
";

/// The keys FTE adds to Hexen II's own.
const HEXEN2_KEYS: &[u8] = b"
bind w +forward
bind a +moveleft
bind s +back
bind d +moveright
bind mouse2 +jump
bind mouse3 +forward
bind x +lookup
cl_forwardspeed 400
";

/// How a file starts whose text is marked as UTF-8.
const UTF8_MARK: &[u8] = b"\xef\xbb\xbf";

/// How nQuake's settings for its bots start.
const FROGBOT: &[u8] = b"// This is nQuake's Frogbot config";

/// What a comment at the head of nQuake's files says.
const NQUAKES: [&[u8]; 2] = [b"nQuake", b"N Q U A K E"];

/// The line of nQuake's that names ezQuake's settings, and what is left of it.
const NQUAKE_CONFIG: &[u8] = b"\nexec configs/config.cfg";
const OWN_CONFIG: &[u8] = b"\nexec config.cfg";

/// Turns a letter into the same one of the console's other colour.
const HIGH: u8 = 0x80;

/// What `cvarreset -h` prints.
const RESET_HELP: &str = "\
cvarreset resets all cvars to default values matching given parameters
Syntax: cvarreset [-ahu] (-g group)/cvar
  -a matches cvar against alternate cvar names
  -g matches using wildcards in group
  -h shows this help message
  -u excludes user cvars
  cvar indicates the cvars to reset, wildcards (*, ?) accepted
A -g or cvar is required
";

/// A file of nQuake's, changed so that it works here.
struct Mended {
    text: Vec<u8>,
    changes: usize,
}

impl Mended {
    /// The mended `script`, or `None` when it is not nQuake's (FTEBI-53.5).
    fn of(script: &[u8]) -> Option<Self> {
        let mut rest = script;
        loop {
            let comment = rest.strip_prefix(b"//")?;
            let end = comment.iter().position(|&byte| byte == b'\n')?;
            let (line, after) = comment.split_at_checked(end)?;
            rest = after.get(1..).unwrap_or_default();
            let mut names = NQUAKES.iter();
            if names.any(|name| line.windows(name.len()).any(|part| part == *name)) {
                break;
            }
        }
        let mut mended = Self {
            text: Vec::with_capacity(rest.len()),
            changes: 0,
        };
        while let Some((&byte, after)) = rest.split_first() {
            if let Some(after) = rest.strip_prefix(NQUAKE_CONFIG) {
                mended.text.extend_from_slice(OWN_CONFIG);
                mended.changes = mended.changes.saturating_add(1);
                rest = after;
            } else if byte == b'^'
                && let Some((&letter, after)) = after.split_first()
            {
                mended.text.push(HIGH | letter);
                mended.changes = mended.changes.saturating_add(1);
                rest = after;
            } else {
                mended.text.push(byte);
                rest = after;
            }
        }
        Some(mended)
    }
}

/// What else becomes of a setting that a command changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// The host keeps it for its next start, `CVAR_ARCHIVE`.
    Saved,
    /// It is a key of the server's info string, `CVAR_SERVERINFO`.
    Told,
}

/// What a command makes of a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) name: String,
    /// The text that it gets.
    pub(crate) text: String,
    /// The text that it is made with, when there is none of the name.
    pub(crate) first: String,
    marks: Vec<Mark>,
}

impl Change {
    /// The setting `name` made with the text that it gets.
    fn new(name: &str, text: String) -> Self {
        Self {
            name: name.to_owned(),
            first: text.clone(),
            text,
            marks: Vec::new(),
        }
    }

    /// Marks the setting, which is one of `cvars`, as the command asks.
    pub(crate) fn mark(&self, cvars: &mut Cvars) {
        for mark in &self.marks {
            match mark {
                Mark::Saved => cvars.save(&self.name),
                Mark::Told if cvars.server_info_name(&self.name).is_none() => {
                    cvars.tell_clients(&self.name);
                }
                Mark::Told => {}
            }
        }
    }
}

/// How the words of a line do not fit its command, which the console prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Misuse {
    Vstr,
    /// `set` and its like without a name or a text.
    Set {
        command: String,
        name: Option<String>,
    },
    Toggle,
    Inc,
    /// `inc` of a setting that there is not.
    Unknown(String),
    ResetHelp,
    ResetOption,
    ResetNothing,
}

impl fmt::Display for Misuse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Vstr => f.write_str("vstr <variablename> : execute a variable command\n"),
            Self::Set { command, name } => {
                let name = name.as_deref().unwrap_or("<var>");
                let flags = if command == "setfl" { " <a|u|s>" } else { "" };
                writeln!(f, "{command} {name} <value>{flags}")
            }
            Self::Toggle => f.write_str("missing cvar name\n"),
            Self::Inc => f.write_str("inc <cvar> [value]\n"),
            Self::Unknown(name) => writeln!(f, "Unknown variable \"{name}\""),
            Self::ResetHelp => f.write_str(RESET_HELP),
            Self::ResetOption => {
                f.write_str("Invalid option for cvarreset\nUse cvarreset -h for help\n")
            }
            Self::ResetNothing => {
                f.write_str("No group or cvars given\nUse cvarreset -h for help\n")
            }
        }
    }
}

/// What the splitting of a line has come to.
#[derive(Clone, Copy)]
enum Within {
    /// Words of their own.
    Words,
    /// A text after `"`.
    Quotes,
    /// A text after `\"`, where a `\` may be before a `"`.
    Escapes,
    /// A comment, up to the line's end.
    Comment,
}

/// `Cbuf_ExecuteLevel`'s next line of `text`, and the rest (FTEBI-53.12).
pub(crate) fn next_line(text: &[u8]) -> (&[u8], &[u8]) {
    let mut within = Within::Words;
    let mut at = 0_usize;
    while let Some(&byte) = text.get(at) {
        let next = text.get(at.saturating_add(1)).copied();
        let mut length = 1_usize;
        match (within, byte, next) {
            (_, b'\n', _) | (Within::Words, b';', _) => {
                let line = text.get(..at).unwrap_or_default();
                let rest = text.get(at.saturating_add(1)..).unwrap_or_default();
                return (line, rest);
            }
            (Within::Quotes | Within::Escapes, b'"', _) => within = Within::Words,
            (Within::Escapes, b'\\', Some(b'"' | b'\\')) => length = 2,
            (Within::Words, b'"', _) => within = Within::Quotes,
            (Within::Words, b'\\', Some(b'"')) => {
                within = Within::Escapes;
                length = 2;
            }
            (Within::Words, b'/', Some(b'/')) => within = Within::Comment,
            (Within::Words | Within::Quotes | Within::Escapes | Within::Comment, _, _) => {}
        }
        at = at.saturating_add(length);
    }
    (text, &[])
}

/// The text of the setting `name`, for a console whose own settings are `own`.
fn text_of<'a>(
    engine: &'a EngineState,
    own: Option<&'a OwnSettings>,
    name: &str,
) -> Option<&'a str> {
    let own = own.and_then(|own| own.get(name)).map(String::as_str);
    own.or_else(|| engine.cvars.text(name))
}

impl Words {
    /// `Cmd_TokenizeString`: the words of a line, as FTE's console cuts it (FTEBI-10.2).
    pub(crate) fn of_fteqw(engine: &EngineState, line: &[u8]) -> Self {
        let mut words = Self::default();
        let mut at = 0_usize;
        loop {
            let rest = line.get(at..).unwrap_or_default();
            let spaces = rest.iter().take_while(|byte| matches!(byte, 1..=b' '));
            at = at.saturating_add(spaces.count());
            if words.argv.len() == 1 {
                let args = line.get(at..).unwrap_or_default();
                words.args = args.strip_suffix(b"\r").unwrap_or(args).to_vec();
            }
            let Some((word, end)) = engine.console_word(line, at) else {
                return words;
            };
            if words.argv.len() < MAX_ARGS {
                words.argv.push(word);
            }
            at = end;
        }
    }

    /// Word `n` as a text, and `None` when there are not so many.
    fn word(&self, n: usize) -> Option<String> {
        let word = self.argv.get(n)?;
        Some(String::from_utf8_lossy(word).into_owned())
    }

    /// `Cmd_Echo_f`: the words after the command with one space between them, and a line feed.
    pub(crate) fn echoed(&self) -> Vec<u8> {
        let mut text = self.argv.get(1..).unwrap_or_default().join(&b' ');
        text.push(b'\n');
        text
    }

    /// `Cmd_Vstr_f`: the text that `vstr` runs, or how to use it. `own` are the console's own
    /// settings.
    pub(crate) fn vstr(
        &self,
        engine: &EngineState,
        own: Option<&OwnSettings>,
    ) -> Result<Vec<u8>, Misuse> {
        let (2, Some(name)) = (self.argv.len(), self.word(1)) else {
            return Err(Misuse::Vstr);
        };
        let text = text_of(engine, own, &name).unwrap_or_default();
        Ok(format!("{text}\n").into_bytes())
    }

    /// What these words do to the settings, when they are one of FTE's commands for them; or how
    /// they do not fit the command. `own` are the console's own
    /// settings.
    pub(crate) fn changes(
        &self,
        engine: &EngineState,
        own: Option<&OwnSettings>,
    ) -> Option<Result<Vec<Change>, Misuse>> {
        let command = self.word(0)?.to_ascii_lowercase();
        Some(match command.as_str() {
            "set" | "seta" | "set_tp" | "setfl" => self.set(engine, &command),
            "toggle" => self.toggle(engine, own),
            "inc" => self.inc(engine, own),
            "cvarreset" => self.cvarreset(engine),
            _ => return None,
        })
    }

    /// `Cmd_set_f`: gives a setting its text, and makes it when there is none (FTEBI-53.11).
    fn set(&self, engine: &EngineState, command: &str) -> Result<Vec<Change>, Misuse> {
        /// The word of `setfl` that has its flags.
        const FLAGS: usize = 3;
        let name = self.word(1).filter(|name| !name.is_empty());
        let (Some(name), Some(text)) = (&name, self.word(2)) else {
            return Err(Misuse::Set {
                command: command.to_owned(),
                name,
            });
        };
        if command == "setfl" {
            let mut change = Change::new(name, text);
            for flag in self.argv.get(FLAGS).into_iter().flatten() {
                match flag {
                    b'a' => change.marks.push(Mark::Saved),
                    b's' => change.marks.push(Mark::Told),
                    // The user's info string is the client's.
                    b'u' => {}
                    _ => return Ok(Vec::new()),
                }
            }
            return Ok(vec![change]);
        }
        let rest = Self::of_fteqw(engine, &self.args).args;
        let text = String::from_utf8_lossy(&self.set_text(&rest)).into_owned();
        let mut change = Change::new(name, text);
        if command == "seta" {
            change.marks.push(Mark::Saved);
        }
        Ok(vec![change])
    }

    /// `Cmd_toggle_f`.
    fn toggle(
        &self,
        engine: &EngineState,
        own: Option<&OwnSettings>,
    ) -> Result<Vec<Change>, Misuse> {
        /// What a setting is made with.
        const OFF: &str = "0";
        /// The word with the text that a setting gets in place of the one before it.
        const OTHER: usize = 3;
        let Some(name) = self.word(1) else {
            return Err(Misuse::Toggle);
        };
        let current = text_of(engine, own, &name).unwrap_or(OFF);
        let text = match self.word(2) {
            Some(wanted) if wanted == current => self.word(OTHER).unwrap_or_else(|| {
                let setting = engine.cvars.setting(&name);
                setting.map_or(OFF, |setting| setting.first()).to_owned()
            }),
            Some(wanted) => wanted,
            None if c_atof(current.as_bytes()) == 0.0 => "1".to_owned(),
            None => OFF.to_owned(),
        };
        Ok(vec![Change {
            first: OFF.to_owned(),
            ..Change::new(&name, text)
        }])
    }

    /// `Cvar_Inc_f`.
    fn inc(&self, engine: &EngineState, own: Option<&OwnSettings>) -> Result<Vec<Change>, Misuse> {
        let (name, by) = match self.argv.as_slice() {
            [_, name] => (name, 1.0),
            [_, name, by] => (name, c_atof(by)),
            _ => return Err(Misuse::Inc),
        };
        let name = String::from_utf8_lossy(name);
        let Some(text) = text_of(engine, own, &name) else {
            return Err(Misuse::Unknown(name.into_owned()));
        };
        let value = written(c_atof(text.as_bytes()) + by);
        Ok(vec![Change::new(&name, value)])
    }

    /// `Cvar_Reset_f`: the settings whose names fit the pattern go back to what they start at
    /// (FTEBI-53.4).
    fn cvarreset(&self, engine: &EngineState) -> Result<Vec<Change>, Misuse> {
        let mut pattern = None;
        for word in self.argv.iter().skip(1) {
            let Some(options) = word.strip_prefix(b"-") else {
                pattern = Some(word);
                continue;
            };
            match options.iter().find(|&&option| option != b'a') {
                None => {}
                // FTE's `u` goes on into its `h`.
                Some(b'u' | b'h') => return Err(Misuse::ResetHelp),
                Some(_) => {
                    return Err(Misuse::ResetOption);
                }
            }
        }
        let Some(pattern) = pattern else {
            return Err(Misuse::ResetNothing);
        };
        let resets = engine.cvars.resets(pattern).into_iter();
        Ok(resets
            .map(|(name, text)| Change::new(&name, text))
            .collect())
    }

    /// The text that `set <name>` gives the setting, where `rest` is the line after the name: what
    /// is in the quotes, or `rest` without a comment and the spaces before it.
    fn set_text(&self, rest: &[u8]) -> Vec<u8> {
        if let ([_, _, text], [b'"', ..] | [b'\\', b'"', ..]) = (self.argv.as_slice(), rest) {
            return text.clone();
        }
        let comment = rest.windows(2).position(|pair| pair == b"//");
        let text = rest.get(..comment.unwrap_or(rest.len()));
        let text = text.unwrap_or_default();
        let end = text
            .iter()
            .rposition(|byte| !matches!(byte, b' ' | b'\t' | b'\r'));
        text.get(..end.map_or(0, |end| end.saturating_add(1)))
            .unwrap_or_default()
            .to_vec()
    }
}

impl World {
    /// Runs `line`, whose words are `words`, when its first one names a command of FTE's console
    /// (FTEBI-39.8, FTEBI-53). Whether it did.
    pub(super) fn fteqw_command(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        words: &Words,
        line: &[u8],
    ) -> bool {
        match (self.console_kind, name) {
            (_, "exec") => {
                self.exec_fteqw(words);
                true
            }
            (ConsoleKind::Host, "fraglogfile") => {
                self.fraglogfile_operator();
                true
            }
            (ConsoleKind::Host, "sv_gamedir") => {
                self.sv_gamedir_operator(words);
                true
            }
            (ConsoleKind::Host, _) | (_, "cvar_lockdefaults" | "cvar_purgedefaults") => {
                let done = self.call(progs).does_command(words, line);
                done.unwrap_or_else(|error| {
                    self.print(format!("{}\n", error.message()));
                    true
                })
            }
            (ConsoleKind::Client | ConsoleKind::Bot, _) => self.client_setting(progs, name, words),
        }
    }

    /// Runs a command for settings on the console of a client, which may have settings of its own.
    fn client_setting(&mut self, progs: &Progs<'_>, name: &str, words: &Words) -> bool {
        let own = self.own_console().map(|console| console.settings.clone());
        let engine = self.server.builtins.engine_mut();
        if name == "vstr" {
            match words.vstr(engine, own.as_ref()) {
                Ok(text) => self.insert_text(&text),
                Err(misuse) => self.print(misuse.to_string()),
            }
            return true;
        }
        match words.changes(engine, own.as_ref()) {
            None => return false,
            Some(Err(misuse)) => self.print(misuse.to_string()),
            Some(Ok(changes)) => {
                for change in changes {
                    let cvars = &mut self.server.builtins.engine_mut().cvars;
                    cvars.create_for_game(&change.name, &change.first, Access::Open);
                    change.mark(cvars);
                    self.set_from_console(progs, &change.name, change.text);
                }
            }
        }
        true
    }

    /// `Cmd_Exec_f`: the file's text goes before the rest of the commands (FTEBI-53.2).
    fn exec_fteqw(&mut self, words: &Words) {
        let [_, file] = words.argv.as_slice() else {
            self.print("exec <filename> : execute a script file\n");
            return;
        };
        let name = String::from_utf8_lossy(file).into_owned();
        if ["../", "..\\", "./", ".\\"]
            .iter()
            .any(|start| name.starts_with(start))
        {
            self.print(format!("exec: {name} is an invalid path\n"));
            return;
        }
        let files = &self.server.files;
        let found = files(&name).or_else(|| files(&format!("{name}.cfg")));
        let is_defaults = name == DEFAULTS;
        let Some(text) = found.or_else(|| is_defaults.then(|| QUAKE_KEYS.to_vec())) else {
            self.print(format!("couldn't exec {name}\n"));
            return;
        };
        let warns = self.setting_is_on("cl_warncmd");
        if warns || self.setting_is_on("developer") || self.setting_is_on("dpcompat_console") {
            self.print(format!("execing {name}\n"));
        }

        let mut script = text.strip_prefix(UTF8_MARK).unwrap_or(&text).to_vec();
        if is_defaults {
            // FTE looks at the whole file, with the mark.
            match (text.len(), block_checksum(&text)) {
                QUAKES => script = QUAKE_KEYS.to_vec(),
                HEXEN2S => script.extend_from_slice(HEXEN2_KEYS),
                _ => {}
            }
        }
        if script.starts_with(FROGBOT) {
            self.print(format!("Refusing to exec nQuake's {name}\n"));
            script.clear();
        } else if let Some(mended) = Mended::of(&script) {
            let is_first = is_defaults || name == "quake.rc" || name == "autoexec.cfg";
            if warns || mended.changes == 0 || !is_first {
                script = mended.text;
                if mended.changes > 0 {
                    let line = format!(
                        "\necho \"fixups for nquake config {name}: {} replacements\"\n",
                        mended.changes
                    );
                    script.extend_from_slice(line.as_bytes());
                }
            } else if is_defaults {
                script = QUAKE_KEYS.to_vec();
            } else {
                self.print(format!(
                    "WARNING: nquake {name} file detected. The file has been ignored.\n"
                ));
                script.clear();
            }
        }
        if is_defaults {
            script.push(b'\n');
            script.extend_from_slice(&self.after_defaults);
            script.extend_from_slice(b"\ncvar_lockdefaults 1\n");
        }
        self.insert_text(&script);
    }
}
