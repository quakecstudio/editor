// SPDX-License-Identifier: GPL-3.0-or-later

//! The QuakeC Studio performance-budget benchmarks.
//!
//! The time benchmarks live in `benches/budgets.rs` and the memory measurements in
//! `benches/memory.rs`, one per row of the two tables in `docs/perf-budgets.md`.
//! `cargo xtask bench` runs them, checks each active one against its budget and the last recorded
//! run, and appends the results to the JSON history. This library holds only the tests of how the
//! memory is counted: a package needs a target besides its benchmarks.

#[cfg(test)]
#[path = "../benches/memory/heap.rs"]
mod heap;

#[cfg(test)]
mod tests {
    use std::hint::black_box;

    use super::heap::{Held, KEPT_BYTES, Rounds, WARM, counted, soaked};

    #[global_allocator]
    static HEAP: peak_alloc::PeakAlloc = peak_alloc::PeakAlloc;

    /// The bytes the test's operations take.
    const TAKEN: usize = 1 << 20;

    // No spec statement: TEST-13, an operation that frees everything leaves nothing, and one that
    // keeps bytes leaves that many; both peak at what they took. One test: another would allocate
    // while it counts.
    #[test]
    fn an_operation_leaves_what_it_keeps() {
        let peak = TAKEN;
        let freed = counted(|| drop(black_box(vec![1_u8; TAKEN])));
        assert_eq!(freed, Held::Peak { peak, left: 0 });
        let given = counted(|| black_box(vec![1_u8; TAKEN]));
        assert_eq!(
            given,
            Held::Peak { peak, left: 0 },
            "what it gives is dropped"
        );
        let kept = counted(|| Box::leak(black_box(vec![1_u8; TAKEN]).into_boxed_slice()).len());
        assert_eq!(kept, Held::Peak { peak, left: TAKEN });
        let mut last = Vec::new();
        let growth = |held| match held {
            Held::Growth { early, last, .. } => last.checked_sub(early),
            Held::Peak { .. } => None,
        };
        let steady = soaked(WARM * 2, || last = black_box(vec![1_u8; TAKEN]));
        assert_eq!(growth(steady), Some(0), "each round frees the one before's");
        drop(last);
        for (freed, grows) in [(Rounds::Freed, 0), (Rounds::Kept, KEPT_BYTES * 10)] {
            let mut kept = Vec::with_capacity(20);
            let held = soaked(WARM * 2, || {
                freed.keep(&mut kept, || black_box(vec![1_u8; KEPT_BYTES]));
            });
            assert_eq!(growth(held), Some(grows), "{freed:?}");
        }
    }
}
