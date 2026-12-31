# qs-differential

Proves that our code does what the original does. It runs the same program in both and compares every step.

It is only for tests, and is never part of the app.

- **Layer:** tests.
- **Spec sections:** [`differential.md`](../../docs/spec/differential.md), with the trace of
  [`trace.md`](../../docs/spec/trace.md), and [`fte-vm.md`](../../docs/spec/fte-vm.md).

## Four comparisons

**The machine that runs QuakeC.** One program runs in id's own code and in our [`qc-vm`](../qc-vm/README.md). Each
writes a **trace**, a list of every statement and what it did. The two must be the same.

`cargo xtask differential`

**The machine that runs FTE's instructions.** Recorded and random programs run in FTEQW's own virtual machine and in
ours. What each statement changed must be the same.

`cargo xtask oracles fte`

**The server that runs an FTE game.** A small program runs in FTEQW's own dedicated server and in ours, on the same
map. What it prints must be the same.

`cargo xtask oracles fte-server`

**The compiler.** One source is compiled by the original compiler, which is id's `qcc` or FTEQCC, and by our
[`qc-codegen`](../qc-codegen/README.md). The two programs need not be the same, but they must do the same. So each
function of both is called many times with the same made-up values, and what it did is compared.

`cargo xtask compiler-diff`

The original programs are written in C and run on their own. We never link to them. [`oracles/`](../../oracles/README.md)
has them.

## How a machine comparison goes

1. A **scenario** file says which map, which players and how many frames (`scenario.rs`).
2. `host.rs` and `host/` play it: they put the entities in the map, let the players in and run the frames.
3. `compare.rs` finds the first place where the traces differ. It also counts how many of the program's statements ran,
   because a comparison that runs little proves little.

## Where things are

| Place | What is there |
| --- | --- |
| `scenario.rs`, `host.rs`, `host/` | A scenario, and playing it |
| `compare.rs` | Comparing two traces |
| `suite.rs`, `runner.rs`, `runner/` | All the scenarios over all the test programs |
| `calls.rs`, `calls/draw.rs` | Comparing two compilers, and the made-up values |
| `fte.rs`, `fte/` | Comparing FTE's virtual machine with ours: the recorded programs, and the random ones |
| `fte_server.rs` | Comparing FTE's server with ours |
| `generate.rs`, `source.rs` | Making random programs: compiled ones, and source |
| `bin/differential.rs`, `bin/compiler-diff.rs` | The two programs that `cargo xtask` runs |

All the comparisons must find no difference before a change can land. Where a difference is right, for example because id's
code does something undefined, `differential.md` lists it.
