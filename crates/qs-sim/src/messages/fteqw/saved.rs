// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/savegame.c, SV_LegacySavegame, SV_Loadgame_Legacy, SV_ExtendedSaveData

//! The names and light styles that FTE writes after the entities of a saved level, which the
//! formats of id's and Hexen II's have no place for (FTEBI-30.12).

use qc_builtins::engine_state::{LIMIT_MAX_LIGHTSTYLES, Precache};
use qc_vm::{ProgramNumber, RunError};
use qs_units::Vec3;

use super::lights::{MOST_STYLES, WHITE};
use super::names::EFFECTS;
use crate::server::{Server, ServerCall};
use crate::spawn::c_atof;
use crate::user_commands::atoi;

const START: &[u8] = b"/*\n// FTE extended savegame\n";
const END: &[u8] = b"*/\n";
const STYLE: &str = "sv.lightstyles";
const MODEL: &str = "sv.model_precache";
const SOUND: &str = "sv.sound_precache";
const EFFECT: &str = "sv.particle_precache";
/// The key of a line that names an added program.
const PROGRAM: &str = "progs";

/// The entities of a saved level, and the lines after them.
pub(crate) fn split_saved(text: &[u8]) -> (&[u8], &[u8]) {
    let start = text.windows(START.len()).rposition(|part| part == START);
    text.split_at(start.unwrap_or(text.len()))
}

/// The globals or the entity that FTE wrote at the start of `text`, and what is after it. FTE writes
/// the end of a line in a value as `\n`, so the first line that is a `}` ends it.
pub(crate) fn split_block(text: &[u8]) -> (&[u8], &[u8]) {
    const LAST: &[u8] = b"\n}\n";
    let end = text.windows(LAST.len()).position(|part| part == LAST);
    text.split_at(end.map_or(text.len(), |end| end.saturating_add(LAST.len())))
}

/// One of the lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line<'a> {
    key: &'a [u8],
    number: usize,
    /// What is between its quotes.
    text: &'a [u8],
    /// What is after them.
    rest: &'a [u8],
}

impl<'a> Line<'a> {
    fn read(line: &'a [u8]) -> Option<Self> {
        let mut halves = line.splitn(2, |byte| *byte == b'"');
        let (head, quoted) = (halves.next()?, halves.next()?);
        let end = quoted.iter().rposition(|byte| *byte == b'"')?;
        let (text, rest) = quoted.split_at(end);
        let mut words = head.split(|byte| *byte == b' ');
        Some(Self {
            key: words.next()?,
            number: usize::try_from(atoi(words.next()?)).ok()?,
            text,
            rest: rest.get(1..)?,
        })
    }
}

impl Server {
    /// `SV_LegacySavegame`'s lines after the entities; none for another engine's game.
    pub(crate) fn saved_lines(&self) -> Vec<u8> {
        let engine = self.builtins.engine();
        if !engine.profile.starts_as_fte() {
            return Vec::new();
        }
        let mut lines = START.to_vec();
        let mut add = |key: &str, number: usize, text: &[u8], after: &str| {
            // A line ends where its text does.
            if !text.contains(&b'\n') {
                lines.extend_from_slice(format!("{key} {number} \"").as_bytes());
                lines.extend_from_slice(text);
                lines.extend_from_slice(format!("\"{after}\n").as_bytes());
            }
        };
        for (style, text) in engine.lightstyles.iter().enumerate() {
            if let Some(text) = text {
                let color = self.fte.style_colors.get(&style).copied().unwrap_or(WHITE);
                let [r, g, b] = color.get();
                add(STYLE, style, text.as_bytes(), &format!(" {r} {g} {b}"));
            }
        }
        for (key, kind) in [(MODEL, Precache::Model), (SOUND, Precache::Sound)] {
            for (number, name) in engine.precache_names(kind).iter().enumerate().skip(1) {
                add(key, number, name.as_bytes(), "");
            }
        }
        for (number, name) in (1..).zip(&self.fte.effects) {
            add(EFFECT, number, name, "");
        }
        lines.extend_from_slice(END);
        lines
    }

    /// Takes the 64 light styles that a saved level has. FTE makes them white, and forgets the
    /// others (`SV_Loadgame_Legacy`).
    pub(crate) fn restore_styles(&mut self, saved: &[Vec<u8>]) {
        let engine = self.builtins.engine_mut();
        for (style, text) in saved.iter().enumerate() {
            engine.set_lightstyle(style, text);
        }
        if engine.profile.starts_as_fte() {
            engine.set_lightstyle_room(LIMIT_MAX_LIGHTSTYLES);
            self.fte.style_colors = (0..LIMIT_MAX_LIGHTSTYLES)
                .map(|style| (style, WHITE))
                .collect();
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// What a level that is kept has of the added programs after [`Server::saved_lines`]: for each
    /// one a line with its number and its file, and its globals (FTEVM-24.13).
    pub(crate) fn added_text(&mut self) -> Vec<u8> {
        let (machine, progs) = self.vm.program();
        let added = machine.added_programs();
        let added: Vec<(ProgramNumber, String)> = added
            .map(|(number, name, _)| (number, name.to_owned()))
            .collect();
        let engine = self.server.builtins.engine_mut();
        let mut text = Vec::new();
        for (number, name) in added {
            text.extend_from_slice(format!("{PROGRAM} {number} \"{name}\"\n").as_bytes());
            text.extend(engine.globals_text(machine, progs, number));
        }
        text
    }

    /// Gives each added program the globals that are after the `lines` of a level. A program that
    /// the start of the level has not added is added.
    pub(crate) fn restore_added(&mut self, lines: &[u8]) -> Result<(), RunError> {
        let end = lines.windows(END.len()).position(|part| part == END);
        let Some(mut rest) = end.and_then(|end| lines.get(end.saturating_add(END.len())..)) else {
            return Ok(());
        };
        while !rest.is_empty() {
            let (block, after) = split_block(rest);
            rest = after;
            let mut parts = block.splitn(2, |byte| *byte == b'\n');
            let line = parts.next().and_then(Line::read);
            let Some((line, globals)) = line.zip(parts.next()) else {
                continue;
            };
            let name = String::from_utf8_lossy(line.text);
            let number = match self.loaded_as(&name) {
                Some(number) => Some(number),
                None => self.load_program(&name)?,
            };
            if let Some(number) = number {
                let (machine, progs) = self.vm.program();
                let engine = self.server.builtins.engine_mut();
                let globals = globals.strip_prefix(b"{").unwrap_or(globals);
                // The block ends with its `}`.
                let _length = engine.read_globals(machine, progs, number, globals);
            }
        }
        Ok(())
    }

    /// `SV_ExtendedSaveData` for each of the `lines` of a saved level. A name that the level's start
    /// has put in its place already stays, and one that the program added late goes after them.
    pub(crate) fn restore_lines(&mut self, lines: &[u8]) {
        if !self.server.builtins.engine().profile.starts_as_fte() {
            return;
        }
        for line in lines.split(|byte| *byte == b'\n') {
            let Some(line) = Line::read(line) else {
                continue;
            };
            let Line {
                key, number, text, ..
            } = line;
            let name = String::from_utf8_lossy(text);
            let engine = self.server.builtins.engine_mut();
            let is_next = |kind| engine.precache_names(kind).len().max(1) == number;
            if key == STYLE.as_bytes() && number < MOST_STYLES {
                let mut shares = line.rest.split(|byte| *byte == b' ').skip(1).map(c_atof);
                let mut share = || shares.next().unwrap_or(1.0);
                let color = Vec3::new(share(), share(), share());
                self.keep_style(number, text, color);
            } else if key == MODEL.as_bytes() && is_next(Precache::Model) {
                self.add_model(&name);
            } else if key == SOUND.as_bytes() && is_next(Precache::Sound) {
                // One that there is no room for is left out, as FTE does.
                engine.precache(Precache::Sound, &name).ok();
            } else if key == EFFECT.as_bytes() {
                let effects = &mut self.server.fte.effects;
                if effects.len().saturating_add(1) == number && number < EFFECTS {
                    effects.push(text.to_vec());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, split_saved};

    // spec FTEBI-30.12: a line has a number and a text in quotes, which may have quotes of its own
    #[test]
    fn a_line_has_its_parts() {
        let line = Line {
            key: b"sv.model",
            number: 3,
            text: b"a \"b\" c",
            rest: b" 1 2",
        };
        assert_eq!(Line::read(b"sv.model 3 \"a \"b\" c\" 1 2"), Some(line));
        let empty = Line {
            text: b"",
            rest: b"",
            ..line
        };
        assert_eq!(Line::read(b"sv.model 3 \"\""), Some(empty));
        for damaged in [
            "",
            "sv.model",
            "sv.model 3 a",
            "sv.model 3 \"a",
            "sv.model -1 \"a\"",
            "\"a\"",
        ] {
            assert_eq!(Line::read(damaged.as_bytes()), None, "{damaged}");
        }
    }

    // spec FTEBI-30.12: the lines are after the entities, in a level that has them
    #[test]
    fn the_lines_are_after_the_entities() {
        let (entities, lines) = split_saved(b"{\n}\n/*\n// FTE extended savegame\nsv.a\n*/\n");
        assert_eq!(entities, b"{\n}\n");
        assert!(lines.starts_with(b"/*\n"));
        assert_eq!(
            split_saved(b"{\n}\n"),
            (b"{\n}\n".as_slice(), [].as_slice())
        );
    }
}
