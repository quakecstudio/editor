// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine's one `rand ()`, which the client and the sound share.

use qs_client::Random;

/// `rand ()`'s linear congruential step, `next = next * 1103515245 + 12345`.
const RAND_MULTIPLIER: u32 = 1_103_515_245;
/// The step's increment.
const RAND_INCREMENT: u32 = 12345;
/// C's `RAND_MAX`, the mask of the value given.
const RAND_MAX: u32 = qs_client::CLIENT_RAND_MAX.unsigned_abs();

/// `rand ()` for the client: a linear congruential generator over C's `RAND_MAX`.
#[derive(Clone)]
pub(crate) struct Rand(u32);

impl Rand {
    /// The engine's first state, as `srand` never runs.
    pub(crate) const fn new() -> Self {
        Self(1)
    }

    fn next(&mut self) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(RAND_MULTIPLIER)
            .wrapping_add(RAND_INCREMENT);
        i32::try_from((self.0 >> 1) & RAND_MAX).unwrap_or(0)
    }
}

/// The client and the sound share the engine's one `rand ()`.
impl Random for Rand {
    fn rand(&mut self) -> i32 {
        self.next()
    }
}

impl qs_sound::Random for Rand {
    fn rand(&mut self) -> i32 {
        self.next()
    }
}
