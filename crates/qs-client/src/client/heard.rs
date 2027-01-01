// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the player read and heard, which an agent asks for afterwards (AGPLAY-2.12,
//! AGPLAY-2.16).

use qc_edict::SoundEntity;
use qs_sim::plain_text;
use qs_sound::{Listener, Volumes};
use qs_units::Vec3;

use super::{SoundRef, SoundStart};

/// How many of the last lines the player read [`super::Client::heard_since`] keeps (AGPLAY-2.12).
pub const HEARD_KEPT: usize = 32;

/// Where a line the player read was shown (AGPLAY-2.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// Printed to the console and its notify lines (`svc_print`).
    Console,
    /// Centred on the screen (`svc_centerprint`, the finale's text).
    Centre,
}

impl Shown {
    /// Its name, as the digest gives it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Centre => "centre",
        }
    }
}

/// A line the player read: where it was shown and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardLine {
    /// Where it was shown.
    pub shown: Shown,
    /// Its text as the message held it.
    pub text: Vec<u8>,
}

/// The first bytes of a console print that colour the rest and are not printed (CON-1.2).
const COLOUR_MARKS: [u8; 2] = [1, 2];

impl HeardLine {
    /// Its text as a player reads it (AGPLAY-2.12): a console print's first byte of 1 or 2
    /// dropped (CON-1.2) and the rest [`plain_text`]'s.
    #[must_use]
    pub fn plain(&self) -> String {
        let text = match (self.shown, self.text.split_first()) {
            (Shown::Console, Some((first, rest))) if COLOUR_MARKS.contains(first) => rest,
            _ => self.text.as_slice(),
        };
        plain_text(text)
    }
}

/// How many of the last sounds the player heard [`super::Client::sounds_since`] keeps (AGPLAY-2.16).
pub const SOUNDS_KEPT: usize = 32;

/// A sound the client started that the player heard (AGPLAY-2.16).
#[derive(Clone, Debug, PartialEq)]
pub struct HeardSound {
    /// The entity it came from, [`SoundEntity::TEMPORARY`] for a temporary entity's.
    pub entity: SoundEntity,
    /// The sound's name, as the server precached it.
    pub name: String,
    /// Where it started.
    pub origin: Vec3,
    /// The volume the player heard it start at on each side.
    pub volumes: Volumes,
}

/// The last `KEPT` things the player heard or read, and how many there were in all.
#[derive(Clone, Debug)]
pub(crate) struct Recent<T, const KEPT: usize> {
    kept: std::collections::VecDeque<T>,
    pub(super) count: u64,
}

impl<T, const KEPT: usize> Default for Recent<T, KEPT> {
    fn default() -> Self {
        Self {
            kept: std::collections::VecDeque::new(),
            count: 0,
        }
    }
}

impl<T, const KEPT: usize> Recent<T, KEPT> {
    /// Keeps `new`, the oldest let go when `KEPT` are kept.
    pub(crate) fn keep(&mut self, new: T) {
        if self.kept.len() >= KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(new);
        self.count = self.count.saturating_add(1);
    }

    /// Those kept after the first `since`, oldest first, and how many there were in all.
    pub(crate) fn since(&self, since: u64) -> (Vec<&T>, u64) {
        let new = usize::try_from(self.count.saturating_sub(since)).unwrap_or(usize::MAX);
        let skip = self.kept.len().saturating_sub(new);
        (self.kept.iter().skip(skip).collect(), self.count)
    }
}

/// The last [`HEARD_KEPT`] lines the player read (AGPLAY-2.12).
pub(crate) type HeardLines = Recent<HeardLine, HEARD_KEPT>;

impl HeardLines {
    pub(crate) fn read(&mut self, shown: Shown, text: &[u8]) {
        if text.is_empty() {
            return;
        }
        self.keep(HeardLine {
            shown,
            text: text.to_vec(),
        });
    }
}

/// The sounds the player heard (AGPLAY-2.16), the names the server precached and the listener
/// the last frame drawn left (`S_Update`).
#[derive(Clone, Debug, Default)]
pub(super) struct Sounds {
    pub(super) heard: Recent<HeardSound, SOUNDS_KEPT>,
    /// How many were heard before the level.
    pub(super) before_level: u64,
    pub(super) names: Vec<String>,
    pub(super) listener: Listener,
}

impl Sounds {
    /// Sound `number` is `name`, which the server added while the level went on (FTEBI-30.9).
    pub(super) fn add_name(&mut self, number: usize, name: &str) {
        let place = number.saturating_sub(1);
        if place >= self.names.len() {
            self.names.resize(number, String::new());
        }
        if let Some(own) = self.names.get_mut(place) {
            name.clone_into(own);
        }
    }

    /// Keeps the sound `start` starts when the player at `viewentity` hears it, its volumes
    /// those `S_StartSound` gives it (SND-2.3).
    pub(super) fn start(&mut self, viewentity: usize, start: &SoundStart) {
        let name = match start.sound {
            // `cl.sound_precache` begins with an empty sound 0 (CLIENT-1.5).
            SoundRef::Index(index) => index
                .checked_sub(1)
                .and_then(|at| self.names.get(at))
                .cloned(),
            SoundRef::Name(name) => Some(name.to_owned()),
        };
        let Some(name) = name else {
            return;
        };
        let view = SoundEntity::new(i32::try_from(viewentity).unwrap_or(i32::MAX));
        let volumes = self.listener.hears(
            view,
            (start.entity, start.origin),
            (start.volume, start.attenuation),
        );
        if volumes != Volumes::SILENT {
            self.heard.keep(HeardSound {
                entity: start.entity,
                name,
                origin: start.origin,
                volumes,
            });
        }
    }
}

/// What the player read and heard since the client was made.
#[derive(Clone, Debug, Default)]
pub(super) struct Heard {
    /// The last lines printed to the console or centred on the screen (AGPLAY-2.12).
    pub(super) lines: HeardLines,
    /// The sounds the player heard, and what they are heard by (AGPLAY-2.16).
    pub(super) sounds: Sounds,
}

impl Heard {
    /// Kept whole as a level ends, since an agent reads it across levels (AGPLAY-2.12,
    /// AGPLAY-2.16): the listener is `S_Update`'s, not `cl`'s.
    pub(super) const fn before_next_level(mut self) -> Self {
        self.sounds.before_level = self.sounds.heard.count;
        self
    }
}
