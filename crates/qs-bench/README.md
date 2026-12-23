# qs-bench

The performance-budget benchmarks: one criterion benchmark per budget in
[`docs/perf-budgets.md`](../../docs/perf-budgets.md) (PRIN-5, ENG-13, TEST-8).

- **Layer:** `tests` in `layers.toml` ([`docs/layers.md`](../../docs/layers.md)); it may depend on
  any crate it benchmarks, and nothing depends on it.
- **Spec sections:** none.
- **Shipped:** no.

The time benchmarks are in `benches/budgets.rs`, in the criterion group `budgets`. A budget marked
`pending` has a placeholder; the issue named in its row replaces the placeholder with the real
measurement and marks the row `active` in the same PR.

`id1_recompile` (active) edits `W_FireAxe` in id 1.01's `weapons.qc` and rebuilds `progs.dat`
through one `qc_sema::Db`, as the editor does after a save. It reads id 1.01 from the directory
in `QS_BENCH_ID1`, which `cargo xtask bench` fetches into the asset cache (`cargo xtask corpus
fetch id-1.01`) and sets.

The memory measurements are in `benches/memory.rs` (TEST-13), one per row of the memory table. Its
global allocator, `peak_alloc`, adds up the bytes taken and freed. `cargo xtask bench` runs the
program once for each row. A soak repeats one operation and reports what the heap held after its
tenth round and after its last. With `--leaking` it keeps something of every round, to prove that
its row would fail.

Run them through xtask, which checks the budgets and records the JSON history:

```bash
cargo xtask bench            # or make bench
cargo xtask bench history
cargo xtask bench soak       # the soaks alone, 20 rounds each
```
