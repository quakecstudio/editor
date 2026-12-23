// SPDX-License-Identifier: GPL-3.0-or-later

//! What an operation holds of the heap, counted by dhat, the global allocator of the program this
//! is in (TEST-13).

use serde::Serialize;

/// The heap one measurement counted, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Held {
    /// What one operation held: the most at once, and what was left once it had ended and what it
    /// gave was dropped. What was held before it began is not counted.
    Peak { peak: usize, left: usize },
    /// What a soak held after its tenth round and after its last, the `rounds`th.
    Growth {
        early: usize,
        last: usize,
        rounds: u32,
    },
}

/// Runs `operation`, drops what it gives and says what it held of `heap`, the program's allocator.
/// Nothing else may allocate meanwhile but what the operation starts.
pub(crate) fn counted<T>(operation: impl FnOnce() -> T) -> Held {
    let heap = peak_alloc::PeakAlloc;
    let before = heap.current_usage();
    heap.reset_peak_usage();
    drop(operation());
    Held::Peak {
        peak: heap.peak_usage().saturating_sub(before),
        left: heap.current_usage().saturating_sub(before),
    }
}

/// The round a soak's growth is counted from: the caches that the first rounds fill are full.
pub(crate) const WARM: u32 = 10;

/// Whether a soak frees what each round made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounds {
    /// It does, as far as the program under test does.
    Freed,
    /// It keeps something of every round, to prove that the row would fail.
    Kept,
}

impl Rounds {
    /// Keeps what `made` gives, when the soak keeps.
    pub(crate) fn keep<T>(self, kept: &mut Vec<T>, made: impl FnOnce() -> T) {
        if self == Self::Kept {
            kept.push(made());
        }
    }
}

/// A soak's count: what the heap held after round [`WARM`], and after the last, what was held
/// before the first included.
pub(crate) struct Soak {
    rounds: u32,
    early: Option<usize>,
}

impl Soak {
    pub(crate) const fn new() -> Self {
        Self {
            rounds: 0,
            early: None,
        }
    }

    /// Counts a round that has ended.
    pub(crate) fn ended(&mut self) {
        self.rounds = self.rounds.saturating_add(1);
        if self.rounds == WARM {
            self.early = Some(peak_alloc::PeakAlloc.current_usage());
        }
    }

    /// What was held, now that the last round has ended.
    pub(crate) fn held(&self) -> Held {
        let last = peak_alloc::PeakAlloc.current_usage();
        // Each row goes between two states, and round WARM ends in the second.
        assert!(
            self.rounds > WARM && self.rounds.is_multiple_of(2),
            "a soak runs an even number of rounds above {WARM}, not {}",
            self.rounds
        );
        Held::Growth {
            early: self.early.unwrap_or(last),
            last,
            rounds: self.rounds,
        }
    }
}

/// Runs `round` for `rounds` rounds, more than [`WARM`] of them, and says what the heap held.
pub(crate) fn soaked(rounds: u32, mut round: impl FnMut()) -> Held {
    let mut soak = Soak::new();
    for _ in 0..rounds {
        round();
        soak.ended();
    }
    soak.held()
}
