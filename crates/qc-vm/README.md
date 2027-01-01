# qc-vm

Runs QuakeC. It carries out the instructions of a `progs.dat` one at a time, as id's engine does. The game, the
debugger and the tests all run programs with it.

- **Layer:** L1 VM.
- **Spec sections:** [`vm.md`](../../docs/spec/vm.md), LIMIT-2 to LIMIT-5 of
  [`limits.md`](../../docs/spec/limits.md), H2-3 of [`hexen2.md`](../../docs/spec/hexen2.md), and
  [`fte-vm.md`](../../docs/spec/fte-vm.md).
- **Ported from:** `pr_exec.c` of id's Quake, uHexen2's for Hexen II, and FTEQW's `engine/qclib/`.

## Four words to know

- A **`Machine`** is the VM's memory: the global variables, the entities, and the functions that are being called.
- A **`Context`** is what an engine function is given while the program waits for it: the machine and the program.
- **`Builtins`** is a trait. It answers when the program calls a function of the engine, such as `traceline`.
  [`qc-builtins`](../qc-builtins/README.md) and [`qs-sim`](../qs-sim/README.md) have the answers.
- An **`Observer`** is a trait too. It is told of each instruction. The tests record a run with one.

## Running a function

`Machine::execute_program` runs one function until it returns:

1. It reads the next instruction and carries it out.
2. A call to a QuakeC function saves the caller's local variables and goes into the function.
3. A call to an engine function goes to `Builtins`. That function can start another run, with
   `Context::execute_program`.
4. A program that runs too long is stopped, because it is most likely in an endless loop.

A mistake in the program gives a `RunError`. It says what went wrong and which functions were being called.

## Two virtual machines

Whoever makes a `Machine` says which game it runs on which engine, with a `GameProfile`. The engine decides the
instructions:

- FTEQW has its own, for every game. They have whole numbers, pointers, arrays and more, and FTEQW lays out memory in
  its own way. A program compiled with `#pragma target fte` needs them.
- Every other engine has the game's own: id's for Quake and QuakeWorld, or Hexen II's.

On FTEQW, a pointer to memory that is not the program's stops the program with FTE's message.

## Where id's engine has no answer

A `progs.dat` can come from anywhere. id's engine does not check it, so a bad one makes the engine read or write
memory that is not the program's. This VM checks first and stops with an error before anything changes. Each such
case is a `Divergence`, and the spec says why.

## Where things are

| Place | What is there |
| --- | --- |
| `machine.rs` | `Machine` |
| `exec.rs` | Starting a run, and the loop that carries out one instruction after another |
| `exec/frame.rs` | Going into a function and coming back from it |
| `exec/host.rs` | The two traits, `Builtins` and `Observer` |
| `exec/context.rs` | `Context` |
| `exec/fault.rs` | Making a `RunError` that says where the program was |
| `ops.rs` | Which function carries out each instruction |
| `ops/` | Those functions: `arithmetic`, `compare`, `logic`, `memory` and `flow`. `operand` reads and writes the numbers they work on |
| `hexen2.rs` | What Hexen II's VM does differently |
| `hexen2/instruction.rs` | Turning an instruction's number into the instruction, for either VM |
| `fte.rs` | Running a program as FTEQW does: its memory, and its loop |
| `fte/execute.rs` | Which function carries out each of FTE's instructions |
| `fte/` | Those functions, one file for each kind of instruction. `program.rs` changes the statements when a program loads, `memory.rs` and `pointer.rs` say what an address reaches, `heap.rs` has the memory a program allocates, `host.rs` is what the engine calls, `watch.rs` has the word that a program watches, and `text.rs` says what a string value is |
| `convert.rs` | Turning a float into a whole number as id's build does. Other crates use it too |
| `error.rs` | `RunError`, and the stack trace |
| `trace.rs` | An observer that records a run as a [`qc-trace`](../qc-trace/README.md) |

## Tests

The tests run the small programs of [`docs/spec/vectors/vm/`](../../docs/spec/vectors/vm/) and check what each
instruction changed. `cargo xtask differential` runs programs in this VM and in id's, and compares every instruction.
`cargo xtask oracles fte` does the same with FTE's instructions and FTEQW's own VM. Its recorded programs are in
[`docs/spec/vectors/fte-vm/`](../../docs/spec/vectors/fte-vm/README.md), and `qs-differential`'s tests run them.
