# qs-bench

Measures how quick the IDE and the game are, and how much memory they take. [`docs/perf-budgets.md`](../../docs/perf-budgets.md)
has a **budget** for each thing measured, such as 8.33 ms from a key press to the letter on the screen.

- **Layer:** `tests`. It may use every crate, and none may use it.
- **Spec sections:** none.

```bash
cargo xtask bench            # measure everything
cargo xtask bench history    # what was measured before
cargo xtask bench soak       # only the search for memory that is never given back
```

It fails when something is over its budget, or more than 10% slower than the last time on the same computer. If a change
is slower for a good reason, `cargo xtask bench --accept` records that.

## Where things are

| Place | What is there |
| --- | --- |
| `benches/budgets.rs` | The time that things take, one benchmark for each row |
| `benches/memory.rs`, `benches/memory/` | The memory that things take |
| `benches/shared/` | What both need: the app, id's code and the maps |
| `src/lib.rs` | Only the tests of how memory is counted |

A **soak** does one thing again and again and looks at the memory after the tenth time and after the last. If it grew,
something is kept that should not be. Each soak also runs once with a leak put in on purpose, and must then fail.

## Adding a budget

Add a row to `docs/perf-budgets.md` and a benchmark with the same name here.
