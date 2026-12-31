# qc-progs

Reads and writes `progs.dat`, the file that the QuakeC compiler makes and the engine runs. It holds the program's
instructions, its functions, its global variables, its fields and its strings.

id's engine trusts the file. This crate does not: it checks every table and every string, and a bad file gives a
`ReadError`.

- **Layer:** L0 formats.
- **Spec sections:** [`progs.md`](../../docs/spec/progs.md), and LIMIT-1 of [`limits.md`](../../docs/spec/limits.md).
  For the other compilers and games: FTEF-23 and FTEF-25 of [`dialect-fteqcc.md`](../../docs/spec/dialect-fteqcc.md),
  QW-1 of [`quakeworld.md`](../../docs/spec/quakeworld.md), and H2-1 to H2-3 of
  [`hexen2.md`](../../docs/spec/hexen2.md).
- **Ported from:** id's `pr_edict.c` and `pr_comp.h`, and the FTEQCC and uHexen2 files that each header names.

## Reading and writing

- `Progs::read` checks a file's bytes and gives a view of them. It copies nothing: a table's records are decoded when
  you ask for them. `Progs` also finds a function, a field or a global by its name.
- `ProgsFile` is a program that you can change, and `write` turns it into bytes.

The version in the header says which format the file has. Version 6 is id's. Version 7 is FTEQCC's, which has 16-bit
and 32-bit forms. id's engine refuses version 7, so code that acts for that engine must look at `Progs::format`.

## Where things are

| Place | What is there |
| --- | --- |
| `read.rs`, `write.rs` | The reader and the writer |
| `read/` | A table of the file, where each one lies, and why a file is refused |
| `records.rs` | The header, and one record of each table |
| `opcode.rs` | The engine instructions of id's Quake |
| `fte_ops.rs`, `hexen2_opcode.rs` | The instructions that FTEQCC and Hexen II add |
| `fte_target.rs` | Which instructions each engine can run, and the output formats that `#pragma TARGET` names |
| `game.rs` | Quake, QuakeWorld and Hexen II, and how to tell their programs apart |
| `engine.rs` | The engines that a mod is written for |
| `profile.rs` | `GameProfile`, a game with the engine that plays it: what each pair decides, such as the instructions and the sizes of messages |
| `limits.rs` | Every limit in the spec, as a named constant |

## Tests

- Any bytes give an answer or an error.
- A file that the reader accepts is written back byte for byte. The exception is a file whose tables overlap: it is
  written in `qcc`'s order, with the same records.

`cargo xtask fuzz qc-progs` feeds it random bytes.
