# qc-codegen

The part of the QuakeC compiler that writes the program. [`qc-sema`](../qc-sema/README.md) reads a module and finds
its errors. This crate takes a module with none, and writes the `progs.dat` that the engine runs.

It writes what the original compilers write. For code written for id's `qcc`, the file is the same byte for byte,
except where QC-27 of [`language.md`](../../docs/spec/language.md) gives a reason. For code written for FTEQCC or
GMQCC, the functions do the same thing in the engine.

- **Layer:** L4 bridges.
- **Spec sections:** QC-13 to QC-22 and QC-25 to QC-27 of [`language.md`](../../docs/spec/language.md), and the
  FTEQCC and GMQCC forms of them in the [`dialect-*.md`](../../docs/spec/README.md) files.
  [`inventory-l4.md`](../../docs/spec/inventory-l4.md) lists each C function and the file here that does its work.
- **Design:** [`back-end.md`](../../docs/design/back-end.md) says why the work is split this way.

## Four words to know

- A **statement** is one instruction of the engine: what to do (its opcode), and up to three places to read and write.
- A **global** is one of the program's numbered places in memory. QuakeC has no stack, so locals are globals too.
- A **`Body`** is one function's statements before their places are chosen. A statement in it names a value, such as
  "what statement 3 made", not a number. This is the intermediate layer, in `ir.rs`.
- The **`Program`** is the file as it is built: the definitions, globals, strings, functions and statements so far.

## From a module to a progs.dat

1. `compile_module` in `lib.rs` asks `qc-sema` about the module, and stops if it has errors.
2. `Module::compile` in `module.rs` does the rest in order. It goes through each file's declarations in the order that
   they are written, because that order decides the numbers in the file.
3. `Compiler::item` in `compile.rs` adds a variable to the `Program`, or compiles a function.
4. For a function, `lower/` turns the body that `qc-sema` checked into a `Body`. `lower/vanilla.rs` chooses the
   statements that `qcc` would, and `lower/fteqcc.rs` the ones that FTEQCC would.
5. `compile/allocate.rs` gives each value in the `Body` a place. Vanilla code takes a new place for each one. FTEQCC
   uses a place again when nothing needs its value any more.
6. `compile/body.rs` writes the statements into the `Program`, with a number for each name.
7. `Compiler::finish` writes the functions that the compiler makes itself, and fills in the numbers that were not
   known until every file was read.
8. `write.rs` makes the tables of the `progs.dat` and the text of `progdefs.h`. `Compiled` holds them, with the
   warnings and the map from statements to lines that the debugger reads.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs`, `module.rs` | `compile_module`, and the order that the work is done in |
| `compile.rs`, `compile/` | Declarations and functions, one file for each kind of thing |
| `compile/body.rs`, `compile/allocate.rs` | Writing a function's statements, and choosing its places |
| `lower/vanilla.rs` | The statements that `qcc` chooses |
| `lower/fteqcc.rs`, `lower/fteqcc/` | The statements that FTEQCC chooses, one file for each kind of expression |
| `ir.rs` | `BodyStatement` and `Name`, what a `Body` is made of |
| `back_end.rs` | Which way of choosing places each compiler uses |
| `program.rs`, `program/` | `Program`: definitions, literals, locals and strings |
| `ops.rs` | The opcode for each operator and pair of types |
| `write.rs` | The tables of the file, and `progdefs.h` |
| `compiled.rs`, `error.rs` | What a build gives, and why one stopped |
| `asm.rs`, `dump.rs`, `annotate.rs`, `report.rs`, `embed.rs`, `precache.rs` | What the compilers print or write beside the progs when a flag asks for it |

## Where to add things

| To add | Go to |
| --- | --- |
| The statements of a kind of expression | Its file in `lower/fteqcc/`, and `lower/vanilla.rs` if `qcc` has it |
| A kind of declaration | `Compiler::item` in `compile.rs`, and a file in `compile/` |
| A function that the compiler writes itself | `Compiler::finish` in `compile.rs` |
| A flag that makes another file | `dump.rs` |

An error that a modder can see belongs in `qc-sema`, so that the editor shows it too. This crate raises only one,
E0512: the program is too big for the format.

## What it does not do

- It reads no source text, only what `qc-sema` says of it.
- It does not improve the code beyond what the original compiler does.
- FTEQCC has forms that `lower/fteqcc.rs` does not cover. `Gap` in `lower/fteqcc/gap.rs` lists them, and a build that
  meets one says which.

## Tests

- The unit tests are in `src/tests/`, with a folder for each spec file. The statements they expect were read from the
  real compilers.
- `cargo xtask oracles id101 <dir>` compiles id's QuakeC 1.01 and compares the whole file with `qcc`'s.
- `cargo xtask compiler-diff` runs every function of both compilers' programs in our VM and compares what they do.
- `cargo xtask oracles codegen` and `cargo xtask oracles gmqcc` compare small programs, written by hand, generated, or
  from GMQCC's own tests.
- `cargo xtask codegen-corpus <dir>...` compiles whole mods.

GMQCC's MIT notice is in [`LICENSE-gmqcc.txt`](LICENSE-gmqcc.txt).
