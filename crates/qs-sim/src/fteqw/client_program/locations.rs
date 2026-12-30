// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2001       Anton Gavrilov
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/zqtp.c, TP_LoadLocFile, TP_LocationName, TP_NewMap
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_getlocationname
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cmd.c, Cmd_ExpandString, Cmd_ExpandCvar

//! The names of a map's places, which players tell each other where they are by (CSM-29.8).

use qc_builtins::EngineState;
use qc_builtins::fte::parse::{Escapes, Quotes, Words, quoted};
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_bytes::atof::strtod;
use qs_units::{Bounds, Vec3};

use super::frame::Connection;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;
use crate::spawn::c_atoi;

/// `MAX_LOC_NAME`: the bytes of a place's name, with its ending 0.
const NAME_SIZE: usize = 48;
/// The numbers of a box: two of its corners.
const CORNERS: usize = 6;
/// What a point is written in, in units.
const POINT_STEP: f32 = 0.125;
/// A place that is this near is the one that the point is in.
const INSIDE: f32 = 0.01;
/// How far a place may be.
const FARTHEST: f32 = 9_999_999.0;

/// A part of the map that has a name.
#[derive(Clone, Debug, PartialEq)]
struct Location {
    area: Bounds,
    name: Vec<u8>,
}

/// `locdata`: the places of a map.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Locations(Vec<Location>);

impl Locations {
    /// `TP_LoadLocFile`: what a file of the folder `locs` says.
    fn read(file: &[u8]) -> Self {
        let end = file.iter().position(|byte| *byte == 0);
        let file = file.get(..end.unwrap_or(file.len())).unwrap_or(file);
        let lines = file.split(|byte| *byte == b'\n').map(|line| {
            let kept = line.iter().filter(|byte| **byte != b'\r');
            kept.copied().collect::<Vec<u8>>()
        });
        Self(lines.filter_map(|line| Location::read(&line)).collect())
    }

    /// The first place that `point` is in, else the nearest.
    fn nearest(&self, point: Vec3) -> Option<&Location> {
        let mut nearest = (self.0.first()?, FARTHEST);
        for location in &self.0 {
            let (mins, maxs) = (location.area.mins(), location.area.maxs());
            let far = (point - point.max(mins).min(maxs)).length();
            if far < nearest.1 {
                nearest = (location, far);
                if far < INSIDE {
                    break;
                }
            }
        }
        Some(nearest.0)
    }
}

impl Location {
    /// A line is a box, whose numbers have commas, or a point.
    fn read(line: &[u8]) -> Option<Self> {
        let first = |wanted: u8| line.iter().position(|byte| *byte == wanted);
        match (first(b','), first(b' ')) {
            (Some(comma), Some(space)) if space < comma => Self::point(line),
            (Some(_), _) => Self::area(line),
            (None, _) => Self::point(line),
        }
    }

    /// `x,y,z,x,y,z,name`.
    fn area(line: &[u8]) -> Option<Self> {
        let mut rest = line;
        let mut numbers = [0.0; CORNERS];
        for number in &mut numbers {
            let (value, read) = strtod(rest);
            *number = double_to_float(value);
            rest = rest.get(read..)?.strip_prefix(b",")?;
            while let [b' ' | b'\t', after @ ..] = rest {
                rest = after;
            }
        }
        let [x, y, z, other_x, other_y, other_z] = numbers;
        let (one, other) = (Vec3::new(x, y, z), Vec3::new(other_x, other_y, other_z));
        let name = match rest {
            [b'"', name @ ..] => name.split(|byte| *byte == b'"').next().unwrap_or(name),
            name => name,
        };
        Some(Self {
            area: Bounds::new(one.min(other), one.max(other)),
            name: cut(name),
        })
    }

    /// `x y z name`, where 8 is one unit.
    fn point(line: &[u8]) -> Option<Self> {
        let mut words = Vec::new();
        let mut at = 0;
        while let Some((word, next)) = Words::Console.next(line, at, Escapes::None) {
            words.push(word);
            at = next;
        }
        let [x, y, z, name @ ..] = words.as_slice() else {
            return None;
        };
        let is_number = c_atoi(x) != 0 || x.first() == Some(&b'0');
        if name.is_empty() || !is_number {
            return None;
        }
        let place = [x, y, z].map(|word| int_to_float(c_atoi(word)) * POINT_STEP);
        Some(Self {
            area: Bounds::at(place.into()),
            name: cut(&name.join(&b' ')),
        })
    }
}

/// A name as it is kept.
fn cut(name: &[u8]) -> Vec<u8> {
    let room = NAME_SIZE.saturating_sub(1);
    name.get(..room).unwrap_or(name).to_vec()
}

/// The settings that a text may name.
struct Expansion<'a>(&'a EngineState);

/// A setting that a text names after a `$`, and how it is written there.
struct Named {
    value: Vec<u8>,
    /// How many bytes of the text its name is.
    length: usize,
}

impl Expansion<'_> {
    /// `Cmd_ExpandString`: `text`, in at most `size` bytes with its ending 0, with the value of each
    /// setting that it names after a `$`.
    fn of(&self, text: &[u8], size: usize) -> Vec<u8> {
        let room = size.saturating_sub(1);
        let mut out = Vec::new();
        let mut rest = text;
        let mut is_quoted = false;
        while let [byte, after @ ..] = rest {
            is_quoted ^= *byte == b'"';
            if *byte != b'$' || (is_quoted && self.0.escapes() == Escapes::None) {
                out.push(*byte);
                rest = after;
                if out.len() >= room {
                    break;
                }
                continue;
            }
            let (put, after) = self.after_dollar(after);
            if out.len().saturating_add(put.len()) >= room {
                break;
            }
            out.extend(put);
            rest = after;
        }
        if out.last() == Some(&b'\r') {
            out.pop();
        }
        out
    }

    /// What stands for a `$` and what is behind it in `text`, and the text that follows.
    fn after_dollar<'t>(&self, text: &'t [u8]) -> (Vec<u8>, &'t [u8]) {
        if let Some(after) = text.strip_prefix(b"$") {
            return (b"$".to_vec(), after);
        }
        let (put, value_is_empty, after) = if let Some(inside) = text.strip_prefix(b"{") {
            let end = inside.iter().position(|byte| *byte == b'}');
            let end = end.unwrap_or(inside.len());
            let (term, after) = inside.split_at_checked(end).unwrap_or((inside, b""));
            let closed = after.strip_prefix(b"}").unwrap_or(after);
            let name = term.strip_prefix(b"-").unwrap_or(term);
            match self.braced(name) {
                Some(value) => {
                    let is_empty = value.is_empty();
                    (value, is_empty, closed)
                }
                None => {
                    let written = text.len().saturating_sub(closed.len());
                    let written = text.get(..written).unwrap_or(text);
                    ([b"$", written].concat(), false, closed)
                }
            }
        } else {
            let end = text.iter().position(|byte| *byte <= b' ' || *byte == b'$');
            let end = end.unwrap_or(text.len());
            let (term, after) = text.split_at_checked(end).unwrap_or((text, b""));
            match self.longest(term) {
                Some(Named { value, length }) => {
                    let is_empty = value.is_empty();
                    let behind = term.get(length..).unwrap_or_default();
                    ([&value, behind].concat(), is_empty, after)
                }
                None => ([b"$", term].concat(), false, after),
            }
        };
        let mut after = after;
        let takes_blanks = text.starts_with(b"-") || text.starts_with(b"{-");
        if takes_blanks && value_is_empty {
            while let [0..=b' ', next @ ..] = after {
                after = next;
            }
        }
        (put, after)
    }

    /// The setting with the longest name that `term` starts with. A `-` in front counts for the
    /// name in FTE, so that the last letter of the name follows the value.
    fn longest(&self, term: &[u8]) -> Option<Named> {
        let name = term.strip_prefix(b"-").unwrap_or(term);
        (0..=name.len()).rev().find_map(|length| {
            let value = self.setting(name.get(..length)?)?;
            Some(Named { value, length })
        })
    }

    /// `Cmd_ExpandCvar` of what stands between braces: a name, and how its value is to be written.
    fn braced(&self, term: &[u8]) -> Option<Vec<u8>> {
        const FORMS: [(&[u8], Form); 4] = [
            (b" ?", Form::Always),
            (b" !", Form::Known),
            (b" q", Form::Quoted),
            (b" asis", Form::Plain),
        ];
        let formed = FORMS.into_iter().find_map(|(ending, form)| {
            let name = term.strip_suffix(ending)?;
            (!name.is_empty()).then_some((name, form))
        });
        let plain = match self.0.escapes() {
            Escapes::None => Form::Plain,
            Escapes::DarkPlaces => Form::Quoted,
        };
        let (name, form) = formed.unwrap_or((term, plain));
        let value = match name.strip_prefix(b"$") {
            Some(name) => self.setting(name).and_then(|name| self.setting(&name)),
            None => self.setting(name),
        };
        match form {
            Form::Plain => value,
            Form::Known => value.map(|value| self.quoted(&value)),
            Form::Always | Form::Quoted => Some(self.quoted(&value.unwrap_or_default())),
        }
    }

    fn quoted(&self, value: &[u8]) -> Vec<u8> {
        const SIZE: usize = 256;
        quoted(value, SIZE, Quotes::Omitted, self.0.escapes())
    }

    fn setting(&self, name: &[u8]) -> Option<Vec<u8>> {
        let name = core::str::from_utf8(name).ok()?;
        let value = self.0.cvars.text(name)?;
        Some(value.as_bytes().to_vec())
    }
}

/// How a setting's value is written.
#[derive(Clone, Copy)]
enum Form {
    Plain,
    /// With its quotes and line ends marked, and as an empty text when there is no such setting.
    Quoted,
    Always,
    /// The same, when there is such a setting.
    Known,
}

impl MapCall<'_, '_, '_> {
    /// `PF_getlocationname`.
    pub(super) fn getlocationname(&mut self) -> Result<(), RunError> {
        const SOMEWHERE: &str = "tp_name_someplace";
        let point = self.point(0)?;
        let mut world = self.world();
        let side = world.side();
        let near = match side.frame.connection {
            Connection::Active => side.locations.nearest(point),
            Connection::None | Connection::Connecting => None,
        };
        let near = near.map(|location| location.name.clone());
        let engine = world.server.builtins.engine();
        let name = match near {
            Some(name) => Expansion(engine).of(&name, NAME_SIZE),
            None => {
                let name = engine.cvars.text(SOMEWHERE).unwrap_or_default();
                name.as_bytes().to_vec()
            }
        };
        self.give_text(name)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `TP_NewMap`: reads the names of the places of the map, in a game for more than one player.
    pub(super) fn load_locations(&mut self, map: &str) {
        let players = self.side().frame.players.len();
        let file = if players > 1 && self.is_on("tp_loadlocs") {
            self.game_file(&format!("locs/{map}.loc"))
        } else {
            None
        };
        self.side().locations = file.map_or_default(|file| Locations::read(&file));
    }
}
