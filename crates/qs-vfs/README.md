# qs-vfs

Finds the game's files. A file such as `progs.dat` can be in several places at once: in id's PAK files, in a mod's
folder, or in the mod's own PAK. The engine looks through them in order and takes the first. This crate looks in the
same order, so the IDE and the game read the same file.

- **Layer:** L0 formats. It reads PAK files with [`qs-pak`](../qs-pak/README.md).
- **Spec sections:** FS-1 to FS-5 and FS-7 to FS-9 of [`filesystem.md`](../../docs/spec/filesystem.md), QW-15 of
  [`quakeworld.md`](../../docs/spec/quakeworld.md), and H2-8 of [`hexen2.md`](../../docs/spec/hexen2.md).
- **Ported from:** the `common.c` of id's Quake and QuakeWorld, id's `wad.c`, uHexen2's `quakefs.c`, and FTE's `fs.c`.

## Using it

A **`Vfs`** is one search path. Make one for the game:

| Function | Game |
| --- | --- |
| `Vfs::new` | Quake, from the engine's command line, such as `-game mymod` |
| `Vfs::quake_world` | QuakeWorld |
| `Vfs::hexen2` | Hexen II, with or without its mission pack |
| `Vfs::fteqw` | Any game, as FTE's engine finds its files. `fteqw_game` then has the game's name and settings |

Then `find` says where a file is, `load` reads it, and `files` lists everything. `load_rerelease` reads the few files
that the 2021 rerelease keeps in a zip beside the game's folder.

The disk is behind the trait `HostFs`. `StdFs` is the real one, and the tests use one in memory.

## Where it differs from id's

- Upper and lower case are the same on every system. id's engine left that to the system.
- A name can never lead out of the game's folder.
- There is no limit on the length of a path or the number of archives.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Vfs`, and Quake's search path |
| `quakeworld.rs`, `hexen2.rs` | The other games' |
| `progs.rs` | Which program file a game's server loads on each engine |
| `fteqw.rs` | FTE's search path. `fteqw/manifest.rs` reads a manifest, and `fteqw/games.rs` has the games FTE knows |
| `archive.rs` | A pack on the search path, a PAK or a zip |
| `host.rs` | `HostFs`, and finding a name in any case |
| `zip.rs`, `zip/write.rs` | Reading a zip, and writing one for a mod that is exported |
| `testing.rs` | What other crates' tests build a game folder with |

## Trying it on a real game

This example lists every file of an install and reads each one. It prints a `failed:` line for a file that one of our
readers cannot read:

```bash
cargo run --release -p qs-vfs --example walk -- -basedir <install> [-game <dir>]
```
