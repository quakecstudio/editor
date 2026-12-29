# qs-install

Finds the copy of Quake or Hexen II that is on your computer, and says which release it is. The game's files are only
read. They are never copied or changed.

[`docs/game-data.md`](../../docs/game-data.md) says where each shop puts the files, and how to get them on a Mac.

- **Layer:** L0 formats.
- **Spec sections:** FS-6 of [`filesystem.md`](../../docs/spec/filesystem.md), and H2-9 of
  [`hexen2.md`](../../docs/spec/hexen2.md).

## From nothing to an install

1. `Title::find_installs` looks where Steam, GOG and the Heroic launcher put games on your system.
2. `Title::examine_folder` looks in a folder that you choose. You may choose the game's folder or the `id1` folder in
   it.
3. Each gives an `Install`: where the original game is, where the 2021 rerelease is, and which mods are beside them.
4. `Install::validate` compares the main files with the published sizes and checksums. It says which editions are
   there, such as shareware or registered, and what is missing.

`link_dir` then makes a link to the game's folder, so that a mod can be run from a folder of its own
([ADR-0008](../../docs/adr/0008-game-directories.md)).

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Title`, `Install`, `Finder` and `Validation` |
| `stores.rs`, `registry.rs`, `vdf.rs` | What each shop writes about its games: folders, the Windows registry, and Steam's text files |
| `known.rs`, `md5.rs` | The published files, and the checksum that names them |
| `link.rs` | Links to folders. On Windows these are junctions, which need no special rights |
| `hexen2.rs` | Hexen II |

## Tests

Every shop on every system is tested on any computer, because the tests give the finder a disk and a registry in
memory. No game file is needed. To see what it finds on yours:

```bash
cargo run --release -p qs-install --example find [-- <folder>...]
```
