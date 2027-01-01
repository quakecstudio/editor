// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ParsePrecache
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rlight.c, R_UpdateLightStyle

//! What FTE's server tells a client besides its game's own messages: names added to the lists
//! after the level's start (FTEBI-30.3), and the colours of light styles (FTEBI-32.2).

use std::collections::BTreeMap;

use qc_vm::convert::int_to_float;
use qs_sim::protocol::fteqw::{
    PRECACHE_EFFECT, PRECACHE_SOUND, STYLE_COLORS, STYLE_TINT_SCALE, STYLE_TINTED, STYLE_WIDE,
    SVC_LIGHTSTYLECOL, SVC_MODELLIST_SHORT, SVC_PRECACHE, SVC_SOUNDLIST_SHORT,
};
use qs_units::Vec3;

use super::game_state::GameState;
use super::{Client, ClientLimits, Event, ModelIndex, Models, ParseError};
use crate::message::Reader;
use crate::scene::StyleRates;

/// `MAX_STYLESTRING`, the NUL included.
const STYLE_TEXT: usize = 64;
/// `MAX_PRECACHE_MODELS`.
const MAX_MODELS: usize = 16384;
/// `MAX_PRECACHE_SOUNDS`.
const MAX_SOUNDS: usize = 4096;
const WHITE: Vec3 = Vec3::splat(1.0);
const BYTE_BITS: u32 = 8;
const SHORT_BITS: i32 = 0xffff;

/// What FTE's server has told a client of the level.
#[derive(Clone, Debug, Default)]
pub(super) struct Told {
    /// The colours of the styles that are not white.
    colors: BTreeMap<usize, Vec3>,
    /// The last message of each thing told of, which a demo started later begins with.
    messages: BTreeMap<Subject, Vec<u8>>,
}

/// What a message of FTE's tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Subject {
    /// A light style.
    Style(usize),
    /// The number of a name, with the bits that say which list it is in.
    Name(usize),
}

impl Told {
    pub(super) fn messages(&self) -> impl Iterator<Item = &[u8]> {
        self.messages.values().map(Vec::as_slice)
    }
}

impl ClientLimits {
    /// `MAX_PRECACHE_MODELS` and `MAX_PRECACHE_SOUNDS` (FTEBI-2.2).
    const fn with_fteqw_lists(self) -> Self {
        Self {
            models: MAX_MODELS,
            sounds: MAX_SOUNDS,
            ..self
        }
    }
}

impl Client {
    /// The client of a server that runs as FTE's does, whose messages it reads too.
    #[must_use]
    pub fn on_fteqw_server(self) -> Self {
        Self {
            limits: self.limits.with_fteqw_lists(),
            fteqw: Some(Told::default()),
            ..self
        }
    }

    /// The messages that tell another client what FTE's server told this one.
    pub(super) fn fteqw_messages(&self) -> impl Iterator<Item = &[u8]> {
        self.fteqw.iter().flat_map(Told::messages)
    }

    /// Reads message `cmd`, which is not one of its game's.
    pub(super) fn read_fteqw(
        &mut self,
        cmd: i32,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        if self.fteqw.is_none() {
            return Err(ParseError::Illegible(cmd));
        }
        match u8::try_from(cmd) {
            Ok(SVC_SOUNDLIST_SHORT) => {
                let before = r.short() & SHORT_BITS;
                return self.parse_soundlist(before, r, models, events);
            }
            Ok(SVC_MODELLIST_SHORT) => {
                let before = r.short() & SHORT_BITS;
                return self.parse_modellist(before, r, models, events);
            }
            _ => {}
        }
        let body = r.rest();
        let subject = match cmd {
            SVC_LIGHTSTYLECOL => Subject::Style(self.read_colored_style(r)?),
            SVC_PRECACHE => Subject::Name(self.read_name(r, models, events)),
            _ => return Err(ParseError::Illegible(cmd)),
        };
        if let Some(told) = &mut self.fteqw {
            let mut message = vec![u8::try_from(cmd).unwrap_or(0)];
            message.extend_from_slice(r.read_since(body));
            told.messages.insert(subject, message);
        }
        Ok(())
    }

    /// How many names a list of QuakeWorld's has room for: `own`, or FTE's `fteqw` (FTEBI-2.2).
    pub(super) const fn list_limit(&self, own: usize, fteqw: usize) -> usize {
        match self.fteqw {
            Some(_) => fteqw,
            None => own,
        }
    }

    /// The names that the next part of a list comes after, 0 when there is none. `said` is the
    /// byte that ends this part, whose `names` names came after `before` others. FTE's server
    /// says no more than the low byte (FTEBI-30.10).
    pub(super) fn next_part(&self, said: i32, before: i32, names: usize) -> i32 {
        match self.fteqw {
            Some(_) if said != 0 => before.saturating_add(i32::try_from(names).unwrap_or(i32::MAX)),
            Some(_) | None => said,
        }
    }

    /// `svcfte_lightstylecol` (FTEBI-32.2): the style's number.
    fn read_colored_style(&mut self, r: &mut Reader<'_>) -> Result<usize, ParseError> {
        let mut number = r.byte();
        let parts = r.byte();
        if parts & STYLE_WIDE != 0 {
            number |= r.byte().wrapping_shl(BYTE_BITS);
        }
        let color = STYLE_COLORS.map(|bit| match parts & bit {
            0 => 0.0,
            _ if parts & STYLE_TINTED != 0 => int_to_float(r.short()) / STYLE_TINT_SCALE,
            _ => 1.0,
        });
        let text = r.string();
        let is_set = !text.is_empty();
        self.set_light_style(number, text)?;
        let style = usize::try_from(number).unwrap_or(0);
        if let Some(told) = &mut self.fteqw
            && is_set
            && Vec3::from(color) != WHITE
        {
            told.colors.insert(style, color.into());
        }
        Ok(style)
    }

    /// Sets the text of light style `number`, white (CLIENT-1.4). FTE's server has more styles
    /// than id's 64.
    pub(super) fn set_light_style(
        &mut self,
        number: i32,
        mut text: Vec<u8>,
    ) -> Result<(), ParseError> {
        let style = usize::try_from(number).map_err(|_| ParseError::LightStyle(number))?;
        let styles = &mut self.level.lightstyles;
        if let Some(told) = &mut self.fteqw {
            text.truncate(STYLE_TEXT.saturating_sub(1));
            told.colors.remove(&style);
            told.messages.remove(&Subject::Style(style));
            if style >= styles.len() {
                styles.resize_with(style.saturating_add(1), Vec::new);
            }
        }
        let slot = styles
            .get_mut(style)
            .ok_or(ParseError::LightStyle(number))?;
        *slot = text;
        Ok(())
    }

    /// `CL_ParsePrecache` (FTEBI-30.3): the name's number, with the bits of its list.
    fn read_name(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> usize {
        let code = usize::try_from(r.short() & SHORT_BITS).unwrap_or(0);
        let name = String::from_utf8_lossy(&r.string()).into_owned();
        let index = code & !(PRECACHE_SOUND | PRECACHE_EFFECT);
        let complaint = |kind: &str, room: usize| {
            let range = format!("outside range 1...{room}");
            Event::Print(format!("svc_precache: {kind} index {index} {range}\n").into_bytes())
        };
        let ClientLimits {
            models: most_models,
            sounds: most_sounds,
            ..
        } = self.limits;
        match code & (PRECACHE_SOUND | PRECACHE_EFFECT) {
            0 if (1..most_models).contains(&index) => {
                self.add_model(index, name, models);
                events.push(Event::PrecacheModel);
            }
            0 => events.push(complaint("model", most_models)),
            PRECACHE_SOUND if (1..most_sounds).contains(&index) => {
                events.push(Event::PrecacheSound { index, name });
            }
            PRECACHE_SOUND => events.push(complaint("sound", most_sounds)),
            _ => {}
        }
        code
    }

    /// Puts the model `name` in the list at `index`. One that cannot be read leaves the place
    /// empty, as a model that `Mod_ForName` does not find is not drawn.
    fn add_model(&mut self, index: usize, name: String, models: &mut dyn Models) {
        match &mut self.state {
            GameState::QuakeWorld(qw) => qw.name_model(ModelIndex::new(index), &name),
            GameState::Quake | GameState::Hexen2(_) => {}
        }
        let level = &mut self.level;
        let length = level.models.len().max(index.saturating_add(1));
        level.models.resize_with(length, || None);
        level.model_names.resize_with(length, String::new);
        let info = models.describe(&name);
        let name = if info.is_some() { name } else { String::new() };
        let before = level
            .models
            .get_mut(index)
            .and_then(|model| core::mem::replace(model, info));
        let name_before = level
            .model_names
            .get_mut(index)
            .map(|own| core::mem::replace(own, name));
        // QW-14.2: the models that a QuakeWorld client adds are after the server's, which are
        // found by their names and so may move.
        if let (Some(model), Some(name)) = (before, name_before) {
            level.models.push(Some(model));
            level.model_names.push(name);
        }
    }

    /// How its light styles run.
    pub(super) fn style_rates(&self) -> StyleRates {
        match self.fteqw {
            Some(_) => StyleRates::Fteqw,
            None => self.state.style_rates(),
        }
    }

    /// The light styles that are not white, each with its colour.
    pub(super) fn style_colors(&self) -> Vec<(usize, Vec3)> {
        let told = self.fteqw.iter();
        told.flat_map(|told| told.colors.iter().map(|(style, color)| (*style, *color)))
            .collect()
    }
}

#[cfg(test)]
mod tests;
