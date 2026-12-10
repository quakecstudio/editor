# qs-bytes

What every reader of id's binary formats shares, so that no format crate depends on another
for it:

- `read_array`: the `N` bytes at an offset of a file's bytes, or `None` past the end. Each
  little-endian integer a format reads is one use of it.
- `crc`: the 16-bit CRC of id's `crc.c` (`crc_init`, `crc_process_byte`, `crc_value`,
  `crc_block`), which the progs.dat header, the PAK directory check and the BSP entity
  override all use.
- `atof`: C's `atof`, the longest prefix of the text that is a number, which vkQuake's
  `stof` and FTEQCC's `#pragma framerate` and `-state-fps=` read.
- `stdio`: C's `fscanf` over a file's bytes (white space, ordinary characters, `%d`, `%i`,
  `%u`, `%f`, `%s`), with `fgetc` and `ungetc`, and `printf`'s `%f`: what the engines' saved
  games are written and read with (H2-15.6). `atof::strtod` gives the length `atof` read.
- `latin1` and `latin1_encode`: QuakeC's text, one character per byte (QC-1.1), read from
  bytes and written back.

- **Layer:** L0 formats. It depends on no other workspace crate.
- **Spec sections:** [PROGS-4](../../docs/spec/progs.md) (the CRC); BUILTIN-18.25 and
  FTEF-14.88 (`atof`); H2-15.6 (`stdio`).
- **Ported from:** id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`:
  `WinQuake/crc.c` (`CRC_Init`, `CRC_ProcessByte`, `CRC_Value`).
