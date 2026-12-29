// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The developer's counts, `devstats` (VIEW-7.10).

use crate::devstats::DevStats;

/// What the client counts, and the warnings the counts gave.
#[derive(Clone, Debug, Default)]
pub(super) struct Counts {
    /// QuakeSpasm's `dev_stats` and `dev_peakstats` (VIEW-7.10).
    pub(super) stats: DevStats,
    /// The warnings the counts gave since the last frame's events (VIEW-7.13).
    pub(super) warnings: Vec<Vec<u8>>,
}

impl Counts {
    /// `CL_ClearState`'s: the counts start again, and the warnings wait for the next events.
    pub(super) fn cleared(self) -> Self {
        Self {
            warnings: self.warnings,
            ..Self::default()
        }
    }
}
