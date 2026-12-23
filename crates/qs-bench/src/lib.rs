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

    use super::heap::{Held, Rounds, WARM, counted, soaked};

    #[global_allocator]
    static HEAP: peak_alloc::PeakAlloc = peak_alloc::PeakAlloc;

    /// The bytes the test's operations take, and how many more or fewer the count may say: the test
    /// harness's own thread allocates a little meanwhile.
    const TAKEN: usize = 1 << 20;
    const SLACK: usize = 1 << 16;

    fn near(counted: usize, bytes: usize) -> bool {
        counted.abs_diff(bytes) < SLACK
    }

    // No spec statement: TEST-13, an operation that frees everything leaves nothing, and one that
    // keeps bytes leaves that many; both peak at what they took. A soak that frees each round grows
    // by nothing, and one that keeps them by every round. One test: another would allocate while it
    // counts.
    #[test]
    fn an_operation_leaves_what_it_keeps() {
        let freed = counted(|| drop(black_box(vec![1_u8; TAKEN])));
        let given = counted(|| black_box(vec![1_u8; TAKEN]));
        let kept = counted(|| Box::leak(black_box(vec![1_u8; TAKEN]).into_boxed_slice()).len());
        for (held, stays) in [(freed, 0), (given, 0), (kept, TAKEN)] {
            assert!(
                matches!(held, Held::Peak { peak, left } if near(peak, TAKEN) && near(left, stays)),
                "{held:?}, not {stays} left"
            );
        }
        for (freed, grows) in [(Rounds::Freed, 0), (Rounds::Kept, TAKEN * 10)] {
            let mut kept = Vec::new();
            let held = soaked(WARM * 2, || {
                freed.keep(&mut kept, || black_box(vec![1_u8; TAKEN]));
            });
            assert!(
                matches!(held, Held::Growth { early, last, .. } if near(last, early + grows)),
                "{freed:?}: {held:?}"
            );
        }
    }
}
