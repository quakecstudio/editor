# qs-pak

Reads and writes PAK files. Quake keeps its game data in them: a PAK is one file that holds many, each with a name
such as `maps/e1m1.bsp`.

- **Layer:** L0 formats.
- **Spec sections:** [`pak.md`](../../docs/spec/pak.md).
- **Ported from:** id's `common.c` and FTE's `fs_pak.c`.

## Reading

- `Pak::read` reads an archive that is in memory.
- `Pak::read_from` reads one from disk. It reads only the list of files, and gets a file's bytes when you ask.
- `Pak::read_fteqw` reads one from disk as FTE's engine does, which takes some that id's refuses.
- `Pak::find` finds a file by name.

A bad archive gives a `PakError`. Which archive wins when two hold the same name is decided in
[`qs-vfs`](../qs-vfs/README.md).

## Writing

`write_pak` in `write.rs` sorts the files by name and adds no times. So the same files always give the same archive. A
`PakWriteError` says what the format cannot hold, such as a name that is too long.

## Tests

For random bytes, both readers give the same answer. An archive made of random files reads back the same.
`cargo xtask fuzz qs-pak` feeds it random bytes.
