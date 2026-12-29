# qc-lno

Reads and writes `.lno` files. A QuakeC compiler can write one beside a `progs.dat`. It gives the source line of
every instruction, and sometimes the column. With it, an error in a running game can name a line of your code.

- **Layer:** L0 formats.
- **Spec sections:** LNO-2 to LNO-6 of [`lno.md`](../../docs/spec/lno.md).

id never defined this format. The spec describes it from the programs that use it: FTEQCC and FTE, GMQCC and
DarkPlaces. Nothing here is a port.

## What is here

| Function | What it does |
| --- | --- |
| `LnoFile::read` | Reads a file's bytes, or gives a `ReadError` |
| `LnoFile::matches` | Says whether the file belongs to a given `progs.dat`, and if not, which count differs first |
| `LnoFile::write` | Gives the bytes back |

A `.lno` has only line numbers. It does not name the source file that a line is in. That name comes from the
`progs.dat`, which knows each function's file.

## Tests

The spec's examples are in `src/vectors.rs`. For any bytes, reading gives an answer or an error, and a file that is
read is written back byte for byte. `cargo xtask corpus build` does the same with the files that FTEQCC writes.
