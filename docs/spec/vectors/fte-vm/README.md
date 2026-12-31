# FTE virtual machine vectors

These are small programs, written as statements, with what FTEQW's own virtual machine did with
each one. They pin [`../../fte-vm.md`](../../fte-vm.md) (FTEVM).

| File | Statements |
| --- | --- |
| [`program.txt`](program.txt) | FTEVM-3, FTEVM-4 |
| [`arith.txt`](arith.txt) | FTEVM-6 |
| [`wide.txt`](wide.txt) | FTEVM-7 |
| [`compare.txt`](compare.txt) | FTEVM-5, FTEVM-8 |
| [`store.txt`](store.txt) | FTEVM-9 |
| [`fields.txt`](fields.txt) | FTEVM-2.7, FTEVM-10 |
| [`pointers.txt`](pointers.txt) | FTEVM-2.1 to FTEVM-2.5, FTEVM-11, FTEVM-12 |
| [`arrays.txt`](arrays.txt) | FTEVM-13 |
| [`flow.txt`](flow.txt) | FTEVM-14, FTEVM-15 |
| [`frames.txt`](frames.txt) | FTEVM-16 |

Every opcode from 66 to 281 is in at least one vector. `qs-differential`'s tests check that, and run
every vector in `qc-vm`.

`cargo xtask oracles fte` builds FTE's virtual machine and compares it with the files, and then runs
random programs in both. `cargo xtask oracles fte --record` writes what FTE does into the `expect:`
lines. Nobody writes those lines by hand.

## Environment

Every vector runs in the same machine, so a vector only states what differs from it:

- 128 global slots, all 0. Slot 28 is `self` and slot 31 is `time`. Vectors keep their own data from
  slot 99 up.
- Three entities: the world, 1 and 2. The most there may be is 600. Each has 110 field slots, all 0.
  The fields of id's `entvars_t` have id's slots: `frame` is 30, `think` 44, `nextthink` 46 and
  `weaponframe` 52.
- A string table with the names of those definitions, which take the first 22 bytes. So the first
  string of a `strings:` line is at offset 22.
- Function 0 is no function. Function 1 starts at statement 1 with no parameters or locals, is named
  `f1`, and is the one that runs. Statement 0 is empty, and `code:` starts at statement 1.
- The map is loaded, so the world is read-only.
- 79 builtins, numbers 0 to 78. Builtin 2 runs the function whose number is in slot 4. Builtin 3 makes a
  temporary string of the string in slot 4. Every other one writes the argument count, a float, to
  slot 1 and copies slot 4 to slot 2.
- The random numbers of DIFF-6.2, from state 1.

## Format

A line that starts with `#` is a comment. A vector starts with `== <name>` and has these lines, in
any order but with `expect:` last:

| Line | Meaning |
| --- | --- |
| `spec: <ID>, ...` | The statements the vector pins |
| `format: 6`, `16`, `32` or `uhexen2` | The program's format. Without it the vector runs in FTE's formats with 16-bit and with 32-bit statements, and does the same in both |
| `numglobals: <n>` | The number of global slots |
| `edicts: <n>` | The number of entities |
| `entry: <n>` | The function that runs |
| `server: loading` | The map is still loading |
| `strings: "<text>" ...` | Strings, in order, each followed by a 0. `\x41` is one byte |
| `defs: <slot>=<type>:<name> ...` | Global definitions: `float`, `vector`, `string`, `entity` or `pointer` |
| `field-defs: <slot>=<name> ...` | Field definitions |
| `globals: <slot>=<value> ...` | Values before the run |
| `fields: e<n>.<slot>=<value> ...` | Values before the run |
| `functions:` | Then a line for each: `<n>: first=<statement> parm_start=<slot> locals=<n> parms=<size>,... name=<name>`, or `<n>: builtin=<number>` |
| `code:` | Then a line for each statement: the opcode's name in FTEQCC's table, or its number, and up to three operands |
| `expect:` | Then a line for each thing the run did |

Values:

| Form | Meaning |
| --- | --- |
| `1.5`, `nan`, `inf` | A float |
| `i5`, `0x3f800000` | A whole number, and a slot's bits |
| `l5`, `d1.5` | A long and a double, each two slots |
| `e1` | An entity |
| `g100` | The address of global slot 100 |
| `p1.105` | The address of field slot 105 of entity 1 |

The lines of `expect:`:

| Line | Meaning |
| --- | --- |
| `run <function>` | A run starts |
| `<statement> <opcode> [builtin=<n>] <slot>=<value> ...` | A statement ran, with every global slot and field slot it changed. Statements are in the order they ended, so a nested run comes before the call that made it |
| `exit` | The run ended |
| `error <statement> "<message>"` | An error ended every run |
| `warning "<line>"` | A line FTE printed. All of them come last |

A changed slot has no type, so its value is written in the shortest of these forms: `0`, `i5` for a
whole number near 0, a float of few digits, `nan`, or the bits. So a slot that holds a long's low half
may look like a float.
