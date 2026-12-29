// SPDX-License-Identifier: GPL-3.0-or-later

//! The random numbers.

/// The deterministic random source of DIFF-6.2: a 32-bit linear congruential state.
///
/// `state = state * 1103515245 + 12345` modulo 2^32; each draw returns `(state >> 16) & 0x7fff`.
/// `random` (BUILTIN-6.6) is the only one of Quake's builtins that draws from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng {
    state: u32,
}

/// The multiplier of DIFF-6.2, `DIFF_RAND_MULTIPLIER`.
pub(super) const DIFF_RAND_MULTIPLIER: u32 = 1_103_515_245;

/// The increment of DIFF-6.2, `DIFF_RAND_INCREMENT`.
pub(super) const DIFF_RAND_INCREMENT: u32 = 12345;

impl Rng {
    /// A source seeded with the scenario's `seed` (DIFF-3.2, DIFF-2.2).
    #[must_use]
    pub const fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// One draw: advances the state and returns `(state >> 16) & 0x7fff` (DIFF-6.2).
    pub fn next_rand(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(DIFF_RAND_MULTIPLIER)
            .wrapping_add(DIFF_RAND_INCREMENT);
        (self.state >> 16) & 0x7fff
    }
}
