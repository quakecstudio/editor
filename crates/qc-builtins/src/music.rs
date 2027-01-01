// SPDX-License-Identifier: GPL-3.0-or-later

//! The names by which a map of Hexen II's gives its music (H2-13.4).

/// One of Hexen II's music keys (H2-13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicKey {
    /// `MIDI`: the MIDI file's name.
    Midi,
    /// `CD`: the CD track.
    Cd,
}

impl MusicKey {
    /// The music key `key` names, compared as `q_strcasecmp` compares, or `None`.
    #[must_use]
    pub fn named(key: &[u8]) -> Option<Self> {
        if key.eq_ignore_ascii_case(b"MIDI") {
            Some(Self::Midi)
        } else if key.eq_ignore_ascii_case(b"CD") {
            Some(Self::Cd)
        } else {
            None
        }
    }
}
