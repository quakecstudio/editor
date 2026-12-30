# qs-bytes

Small functions for reading bytes the way C does. Every crate that reads one of id's file formats uses them.

- **Layer:** L0 formats. It depends on no other crate here.
- **Spec sections:** FTEBI-3.7, FTEBI-16.4 and FTEBI-17 of [`fte-builtins.md`](../../docs/spec/fte-builtins.md), PROGS-4 of [`progs.md`](../../docs/spec/progs.md), BUILTIN-18.25 of
  [`builtins.md`](../../docs/spec/builtins.md), and H2-15.6 of [`hexen2.md`](../../docs/spec/hexen2.md).

| Place | What is there |
| --- | --- |
| `lib.rs` | `read_array` gives the bytes at a place in a file, or `None` past its end. `latin1` and `latin1_encode` turn QuakeC's text, one byte to a character, into Rust's and back |
| `crc.rs` | The checksum that `progs.dat` and PAK files carry, ported from id's `crc.c` |
| `atof.rs` | C's `atof` and `strtod`: the number at the start of a text |
| `stdio.rs` | C's `fscanf`, and `printf`'s `%f`. The engines read and write saved games with them |
| `integer.rs` | C's `strtoll` and `strtoull`: the whole number at the start of a text |
| `cursor.rs` | A place in a text, which reads 0 past the end as C does |
| `json.rs` | JSON as FTEQW reads it, which is more lenient than the standard |
| `unicode.rs` | UTF-8 as FTEQW reads and writes it |
