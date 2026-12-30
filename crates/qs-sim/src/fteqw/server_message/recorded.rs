// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_demo.c, CL_Record_ParticlesStaticsBaselines, CL_Record_Lightstyles, CL_RecordInitialStats
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_WriteCustomTEnt

//! What a client writes at the start of a demo of what it knows already (FTENET-12).

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::MessageReader;
use crate::fteqw::client_program::{MAX_STATS, Stats};
use crate::fteqw::deltas::{Gone, SVC_UPDATE_ENTITIES};
use crate::fteqw::lights::{ALL_COLORS, SVC_COLORED_STYLE, TINT_SCALE, TINTED, WIDE};
use crate::fteqw::precaching::{PRECACHE_PARTICLE, SVC_PRECACHE};
use crate::fteqw::sent::SentEntity;
use crate::fteqw::states::static_command;
use crate::fteqw::stats::{SVC_STAT_FLOAT, SVC_STAT_TEXT, SVC_WHOLE};
use crate::fteqw::tents::{DEFINES, SVC_CUSTOM_EFFECT};
use crate::messages::{Message, Overflow};
use crate::protocol::Protocol;

/// `MAX_OVERALLMSGLEN`.
pub const LONGEST_MESSAGE: usize = 65536;
const FULL: usize = LONGEST_MESSAGE.div_euclid(2);

/// What a client knows beside what its [`MessageReader`] keeps.
#[derive(Clone, Copy, Debug)]
pub struct Recorded<'r> {
    pub game: Game,
    pub protocol: Protocol,
    pub statics: &'r [SentEntity],
    pub stats: &'r Stats,
    /// The light styles that have a colour: their patterns and colours, by their numbers.
    pub styles: &'r BTreeMap<usize, (Vec<u8>, Vec3)>,
}

/// The messages of a demo, none of them longer than a demo may hold.
struct Messages {
    message: Message,
    done: Vec<Vec<u8>>,
}

impl Messages {
    fn new(protocol: Protocol) -> Self {
        Self {
            message: Message::new(LONGEST_MESSAGE, Overflow::Fatal).with_protocol(protocol),
            done: Vec::new(),
        }
    }

    /// Starts a new message when this one is half full.
    fn flush(&mut self) {
        if self.message.len() > FULL {
            self.done.push(self.message.take());
        }
    }

    fn into_done(mut self) -> Vec<Vec<u8>> {
        if !self.message.is_empty() {
            self.done.push(self.message.take());
        }
        self.done
    }

    fn write_styles(&mut self, styles: &BTreeMap<usize, (Vec<u8>, Vec3)>) {
        for (number, (pattern, color)) in styles {
            let [low, high, ..] = number.to_le_bytes();
            let wide = if high == 0 { 0 } else { WIDE };
            self.message.write_byte(SVC_COLORED_STYLE);
            self.message.write_byte(low.into());
            self.message.write_byte(TINTED | ALL_COLORS | wide);
            if high != 0 {
                self.message.write_byte(high.into());
            }
            for part in color.get() {
                self.message.write_short(float_to_int(part * TINT_SCALE));
            }
            self.message.write_string(pattern);
            self.flush();
        }
    }

    /// The stats that are not 0. FTEQW writes the whole part of one that has a fraction, as a
    /// long where its reader has a float; this writes the float.
    fn write_stats(&mut self, stats: &Stats) {
        for (number, stat) in (0..).zip(0..MAX_STATS) {
            let (whole, float) = (stats.whole(stat), stats.number(stat));
            if whole != 0 || float != 0.0 {
                let is_whole = int_to_float(whole).to_bits() == float.to_bits();
                if is_whole {
                    self.message.write_byte(SVC_WHOLE.into());
                    self.message.write_byte(number);
                    self.message.write_long(whole);
                } else {
                    self.message.write_byte(SVC_STAT_FLOAT.into());
                    self.message.write_byte(number);
                    self.message.write_float(float);
                }
            }
            let text = stats.text(stat);
            if !text.is_empty() {
                self.message.write_byte(SVC_STAT_TEXT.into());
                self.message.write_byte(number);
                self.message.write_string(text);
            }
            self.flush();
        }
    }
}

impl MessageReader {
    /// The messages that tell another client all that this one knows of FTEQW's server.
    #[must_use]
    pub fn recorded(&self, known: Recorded<'_>) -> Vec<Vec<u8>> {
        let mut messages = Messages::new(known.protocol);
        for (number, name) in (0..).zip(&self.effect_names).skip(1) {
            if name.is_empty() {
                continue;
            }
            messages.message.write_byte(SVC_PRECACHE.into());
            let code: i32 = PRECACHE_PARTICLE.into();
            messages.message.write_short(code | number);
            messages.message.write_string(name);
            messages.flush();
        }
        for (number, definition) in self.custom.definitions() {
            messages.message.write_byte(SVC_CUSTOM_EFFECT);
            messages.message.write_byte(DEFINES);
            messages.message.write_byte(number.into());
            messages.message.write_bytes(definition);
            messages.flush();
        }
        for sent in known.statics {
            let command = static_command(known.game);
            messages.message.write_byte(command.into());
            messages.message.write_whole_entity(sent);
            messages.flush();
        }
        messages.write_styles(known.styles);
        messages.write_stats(known.stats);
        self.write_entities(&mut messages);
        messages.into_done()
    }

    /// The entities, in as many messages as they need. FTEQW's client has its server send them
    /// again instead.
    fn write_entities(&self, messages: &mut Messages) {
        let mut entities = self.entities.entities.iter().peekable();
        let mut is_first = true;
        while is_first || entities.peek().is_some() {
            let message = &mut messages.message;
            message.write_byte(SVC_UPDATE_ENTITIES.into());
            message.write_float(self.entities.time);
            if is_first {
                message.write_delta_entity(EdictNumber::WORLD, Gone::Yes);
            }
            is_first = false;
            while message.len() <= FULL
                && let Some((number, sent)) = entities.next()
            {
                message.write_delta_entity(*number, Gone::No);
                message.write_whole_entity(sent);
            }
            message.write_short(0);
            messages.flush();
        }
    }
}
