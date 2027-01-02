# The game filesystem

Prefix: `FS` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how the engine turns a base directory and command-line options into a search path of
directories and PAK archives, and how it finds a file on that path. It is as implemented by
`WinQuake/common.c` in [id-Software/Quake](https://github.com/id-Software/Quake) at commit
`bf4ac424ce754894ac8f1dae6a3981954bc9852d`. FS-5 has the 2021 rerelease's layout, and FS-6 how
QuakeC Studio recognises an install and its files. The archive format is [`pak.md`](pak.md). FS-1 to
FS-5 are implemented by `crates/qs-vfs` ([#42](https://github.com/quakecstudio/editor/issues/42));
FS-6 by `crates/qs-install` ([#43](https://github.com/quakecstudio/editor/issues/43)).

Paths below are written with `/`, which is what the engine's `sprintf` calls insert.

## FS-1 Building the search path

**Source:** `WinQuake/common.c`, `COM_InitFilesystem`, `COM_AddGameDirectory` and
`COM_CheckParm`; the default base directory from `WinQuake/sys_win.c`, `WinMain`,
`WinQuake/sys_dos.c`, `main`, and `WinQuake/sys_linux.c`, `main`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

The search path is a singly linked list searched from its head. `COM_AddGameDirectory`
pushes the directory onto the head and then pushes `pak0.pak`, `pak1.pak`, ... on top of
it, so within one game directory the archives come before the loose files, and each game
directory added later comes before everything added earlier.

### Behaviour

- **FS-1.1** **Withdrawn** 2026-11-30: it said the first occurrence of every option wins,
  which `-game` no longer follows (FS-1.11). Replaced by FS-1.10.
- **FS-1.2** The base directory is the argument after `-basedir` if there is one;
  otherwise the host's default, which is the current working directory on Windows
  (`sys_win.c`) and DOS (`sys_dos.c`) and `.` on Linux (`sys_linux.c`).
- **FS-1.3** If the base directory ends with `/` or `\`, exactly one such character is
  removed; any others stay. `-basedir ..//base//` gives the game directory
  `..//base//id1`. An empty base directory stays empty, giving `/id1`.
- **FS-1.4** Adding a game directory `D` puts `D` at the head of the search path. Then for N = 0, 1,
  2, ... it puts the archive `D/pakN.pak` (N in decimal, no padding) at the head. It stops at the
  first N whose file cannot be opened. The result, from the head, is `D/pakK.pak`, ...,
  `D/pak1.pak`, `D/pak0.pak`, `D`: a game directory's archives are searched before its loose files,
  and higher-numbered archives before lower ones.
- **FS-1.5** The archive scan stops at the first missing number: with `pak0.pak` and
  `pak2.pak` but no `pak1.pak`, `pak2.pak` is never loaded. With no `pak0.pak` the game
  directory has only its loose files. A missing archive is not an error, and neither is a
  missing game directory.
- **FS-1.6** An archive that opens but fails to load (PAK-1, PAK-2) is fatal; it is not
  skipped.
- **FS-1.7** Game directories are added in this order, each in front of the previous
  ones: `<base>/id1` always; `<base>/rogue` if `-rogue` is given; `<base>/hipnotic` if
  `-hipnotic` is given; `<base>/<value>` if `-game <value>` is given. The order does not
  depend on the order of the options on the command line, so with both `-rogue` and
  `-hipnotic`, `hipnotic` is searched before `rogue`.
- **FS-1.8** The value of `-game` is appended to `<base>/` as given: it is not checked,
  and it may contain `/` or `..`. `-game` marks the game as modified (FS-4.3). `-game id1`
  adds `id1` a second time, which changes no lookup result.
- **FS-1.9** **Withdrawn** 2026-11-30: it named the last directory FS-1.7 adds, before
  `-game` could add more than one (FS-1.11). Replaced by FS-1.12.
- **FS-1.10** Command-line options are matched against the arguments after the program
  name, exactly and case-sensitively (`Q_strcmp`), and the first occurrence wins, except
  `-game`'s (FS-1.11). An option that takes a value (`-basedir`, `-game`, `-cachedir`) is
  ignored when it is the last argument.
- **FS-1.11** Every `-game <value>` after the first adds `<base>/<value>` too, in the order of the
  command line, each in front of the ones before: `-game mg3 -game mymod` searches `mymod`, then
  `mg3`, then `id1`. This is a deliberate divergence from id's engine, which reads the first `-game`
  alone. It is Ironwail's `COM_InitFilesystem`, "`for(i = 0;;) { i = COM_CheckParmNext (i, "-game");
  if (!i || i >= com_argc-1) break; ... COM_AddGameDirectory (p); }`" (`Quake/common.c`,
  andrei-drexler/ironwail@`08d578136ff43d7d1ef38e636dfbfd3e844be7cd`). It is how a mod built on an
  add-on of the game is played over that add-on's files (PRJ-2.13). A command line with one `-game`
  reads as id's does. A `-game` that is the last argument adds nothing, as "`i >= com_argc-1`" stops
  there. Ironwail's loop also stops the engine for two kinds of value:
  - one that is not one directory name ("`gamedir should be a single directory name, not a path`");
  - one that names no directory ("`No such game directory`").

  Neither check is made here, where every value is added as id adds the first (FS-1.5, FS-1.8). The
  preview host checks the name on its own command line (ADR-0008).
- **FS-1.12** The game directory the engine writes to (`com_gamedir`, used by
  `COM_WriteFile`) is the last directory FS-1.7 and FS-1.11 add.
- **FS-1.13** The game's names are those of the directories FS-1.7 and FS-1.11 add after
  `id1`, as the command line gives them and in the order they are added: `-rogue`'s
  `rogue`, `-hipnotic`'s `hipnotic`, then each `-game`'s value. `id1` is not among them, and
  with none of the options there are none. They are Ironwail's `com_gamenames`,
  "`//eg: "hipnotic;quoth;warp" ... no id1`", which its `COM_AddGameDirectory` appends each
  directory's name to after `COM_ResetGameDirectories("")` empties it behind `id1`
  (`Quake/common.c`, andrei-drexler/ironwail@`08d578136ff43d7d1ef38e636dfbfd3e844be7cd`). The
  same function reads each name to turn the mission packs' flags on (CLIENT-3.4).

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FS_GAMENAME` | `id1` | `WinQuake/quakedef.h`, `GAMENAME` used by `COM_InitFilesystem` |
| `FS_PAK_NAME` | `pak%i.pak` | `WinQuake/common.c`, the `sprintf` format in `COM_AddGameDirectory` |

### Test vectors

Checked on 2026-10-16 against id's code: `COM_CheckParm`, `COM_FileExtension` and the whole "QUAKE
FILESYSTEM" block of `common.c` (`COM_FindFile`, `COM_LoadFile`, `COM_LoadPackFile`,
`COM_AddGameDirectory`, `COM_InitFilesystem` and their data) were copied unchanged from the pinned
commit. They were built with the system C compiler, with `Sys_File*` on `stdio`, `Hunk_Alloc` on
`calloc`, `host_parms.basedir` = `.` and no cache directory. The tree, built by a script under the
base directory:

| Path | Contents |
| --- | --- |
| `id1/pak0.pak` | `a.txt` = `id1-pak0`, `progs.dat` = `pak0-progs`, `f.txt` = `pak0-f` |
| `id1/pak1.pak` | `a.txt` = `id1-pak1` |
| `id1/pak3.pak` | `d.txt` = `id1-pak3` (there is no `pak2.pak`) |
| `id1/a.txt`, `id1/b.txt`, `id1/sub/c.txt` | `id1-loose`, `id1-loose-b`, `id1-loose-c` |
| `mod/pak0.pak` | `e.txt` = `mod-pak0` |
| `mod/a.txt`, `mod/progs.dat` | `mod-loose`, `mod-progs` |
| `rogue/pak0.pak`, `hipnotic/pak0.pak` | `f.txt` = `rogue-f`, `hipnotic-f` |

| Options | Search path, head first | Lookups | Statements |
| --- | --- | --- | --- |
| none | `./id1/pak1.pak`, `./id1/pak0.pak`, `./id1` | `a.txt` = `id1-pak1`; `b.txt` = `id1-loose-b`; `d.txt` not found | FS-1.4, FS-1.5, FS-3.1 |
| `-game mod` | `./mod/pak0.pak`, `./mod`, then the three above; game directory `./mod` | `a.txt` = `mod-loose`; `e.txt` = `mod-pak0`; `progs.dat` = `mod-progs` | FS-1.7, FS-1.12, FS-3.1 |
| `-hipnotic -rogue -game mod` | `mod` (2), `hipnotic` (2), `rogue` (2), `id1` (3) | `f.txt` = `hipnotic-f` | FS-1.7 |
| `-game` as the last argument | as with no options | `a.txt` = `id1-pak1` | FS-1.10 |
| `-basedir ..//base//` | `..//base//id1/pak1.pak`, ... | `a.txt` = `id1-pak1` | FS-1.3 |

## FS-2 Options that replace or bend the search path

**Source:** `WinQuake/common.c`, `COM_InitFilesystem`, `COM_FileExtension` and
`COM_FindFile` (id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

### Behaviour

- **FS-2.1** **Withdrawn** 2026-11-30: it named the game directory of FS-1.9, itself
  withdrawn. Replaced by FS-2.6, the same but for that.
- **FS-2.6** `-path` discards the search path built by FS-1 and builds a new one from the
  arguments that follow it, up to the end or the first argument starting with `+` or `-`.
  Each is put at the head in turn, so the last one listed is searched first. `-path` with
  no such argument leaves the search path empty. It does not change the game directory of
  FS-1.12, and it marks the game as modified (FS-4.3).
- **FS-2.2** A `-path` argument whose extension (FS-2.3) is exactly `pak` is loaded as an
  archive; if it cannot be opened, the engine stops with the fatal error `Couldn't load
  packfile: <argument>`. Any other argument is a directory, and it is not checked to exist.
- **FS-2.3** A `-path` argument's extension is the text after the first `.` anywhere in
  it, at most 7 bytes, compared case-sensitively. So `mod/pak0.pak` is an archive, but
  `./id1/pak0.pak` (extension `/id1/pa`) and `id1/PAK1.PAK` (extension `PAK`) are
  directories.
- **FS-2.4** With `-proghack`, a lookup of exactly `progs.dat` starts at the second
  element of the search path instead of the first. No other name is affected.
- **FS-2.5** QuakeC Studio does not implement `-cachedir` (a deliberate divergence). In id's engine
  it copies loose files from the search path into a local cache directory and reads the copy. It is
  off unless asked for on every platform (`sys_win.c` sets `parms.cachedir = NULL`, and
  `sys_linux.c` has "caching is disabled by default, use -cachedir to enable"). It exists to speed
  up installs on network drives, which is not a property of game data.

### Test vectors

Same build and tree as FS-1.

| Options | Search path, head first | Lookups | Statements |
| --- | --- | --- | --- |
| `-path id1 mod/pak0.pak` | `mod/pak0.pak`, `id1`; game directory still `./id1` | `a.txt` = `id1-loose`; `e.txt` = `mod-pak0`; `f.txt` not found | FS-2.6, FS-2.2 |
| `-path ./id1/pak0.pak` | the directory `./id1/pak0.pak` | `a.txt` not found | FS-2.3 |
| `-path id1/PAK1.PAK` | the directory `id1/PAK1.PAK` | `a.txt` not found | FS-2.3 |
| `-path id1 +map start mod` | `id1` | `a.txt` = `id1-loose` | FS-2.6 |
| `-path nope.pak` | none | Error `Couldn't load packfile: nope.pak` | FS-2.2 |
| `-game mod -proghack` | as `-game mod` | `progs.dat` = `mod-progs` (the archive `mod/pak0.pak` is skipped, the directory `mod` is not) | FS-2.4 |

## FS-3 Finding a file

**Source:** `WinQuake/common.c`, `COM_FindFile`, `COM_OpenFile` and `COM_LoadFile`;
`WinQuake/sys_win.c`, `Sys_FileTime` and `findhandle`
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

`COM_FindFile` walks the search path from the head and stops at the first element that
has the file. For a directory it builds `<directory>/<name>` with `sprintf` into a
`MAX_OSPATH` buffer and tests it with `Sys_FileTime`, which on Windows is "can `fopen`
open it for reading".

### Behaviour

- **FS-3.1** A lookup returns the file from the first element of the search path, from
  the head, that has it. Elements after that one are not consulted, and nothing is merged
  across elements.
- **FS-3.2** An archive element has a name if one of its entries matches by PAK-3.1.
- **FS-3.3** A directory element has a name if the file `<directory>/<name>` exists and
  can be opened for reading. The name is joined with a single `/` and not otherwise
  changed.
- **FS-3.4** In the shareware game (FS-4.2), directory elements are skipped for any name
  that contains `/` or `\`; archive elements are not affected. A loose `progs.dat` is still
  found; a loose `maps/start.bsp` is not.
- **FS-3.5** A name found nowhere is not an error at this level: the lookup reports no
  file, and the caller decides (`COM_LoadFile` returns `NULL`).
- **FS-3.6** A found file's size is the entry's `filelen` for an archive, or the file's
  length for a directory. `COM_LoadFile` returns its bytes followed by one NUL byte that is
  not counted in the size, so text files can be parsed as C strings.
- **FS-3.7** Names in directory elements, the archive names of FS-1.4 and the game directory names
  of FS-1.7 are matched ASCII case-insensitively on every OS. id's code leaves this to the host
  filesystem, so the answer differs by platform. This spec fixes the answer of the DOS and Windows
  reference builds, whose filesystems ignore case. So an install copied from a CD (`ID1/PAK0.PAK`)
  or a mod made on Windows behaves the same on macOS and Linux. Archive entries stay case-sensitive
  (PAK-3.1).
- **FS-3.8** A name that is absolute (starts with `/` or `\`, or a drive letter and `:`),
  or that has a `..` path component, never matches a directory element (a deliberate
  divergence). id's code joins it unchanged, so it can read files outside the game
  directory; QuakeC Studio confines reads to the install. Such a name still matches an
  archive entry with exactly that name (PAK-3.1).
- **FS-3.9** QuakeC Studio puts no limit on path lengths (a deliberate divergence). id's
  engine builds search-path and archive paths in `MAX_OSPATH` (128-byte) buffers with
  `strcpy` and `sprintf`, which overflow, undefined, when the joined path is longer; the
  length depends on where the player installed the game, not on the game data.
- **FS-3.10** QuakeC Studio puts no limit on the number of archives (a deliberate
  divergence). On Windows, id's engine has `MAX_HANDLES` 10 file handles, of which
  `findhandle` uses slots 1 to 9; every loaded archive holds one for the whole session, and
  running out is the fatal error `out of handles`. That is a limit of one host's file
  layer, not of the format.
- **FS-3.11** A symbolic link, or a Windows junction, to a directory is a directory to every lookup.
  A game directory, an archive's folder or a loose file's path may pass through one. The host
  follows it in the same way when id's engine opens the joined path (FS-3.3). A listing of a
  directory element's files does not descend into one, so a link loop cannot hang it; a link to a
  file is a file.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FS_MAX_OSPATH` | 128 | `WinQuake/quakedef.h`, `MAX_OSPATH` used by `COM_FindFile` and `COM_AddGameDirectory` |
| `FS_MAX_HANDLES` | 10 | `WinQuake/sys_win.c`, `MAX_HANDLES` used by `findhandle` |

### Test vectors

Same build and tree as FS-1; FS-3.7 to FS-3.10 are QuakeC Studio's answers and have no id
vector.

| Options | Lookups | Statements |
| --- | --- | --- |
| none | `a.txt` = `id1-pak1` (`pak1.pak` before `pak0.pak` before the loose `id1/a.txt`) | FS-3.1, FS-3.2 |
| none | `b.txt` = `id1-loose-b`, size 11 (the file's length; the NUL `COM_LoadFile` appends is not counted) | FS-3.6 |
| none | `sub/c.txt` = `id1-loose-c`, 11 bytes | FS-3.3, FS-3.6 |
| none | `e.txt` not found, size -1 | FS-3.5 |
| shareware (`static_registered` 0) | `a.txt` = `id1-pak1`; `sub/c.txt` not found | FS-3.4 |

## FS-4 Registered and shareware

**Source:** `WinQuake/common.c`, `COM_CheckRegistered`, `COM_Init` and the `pop` table
(id-Software/Quake@`bf4ac424ce754894ac8f1dae6a3981954bc9852d`).

`COM_Init` runs `COM_CheckRegistered` right after `COM_InitFilesystem`. `static_registered`
starts at 1 ("only for startup check, then set"), and `COM_CheckRegistered` opens
`gfx/pop.lmp` before it sets `static_registered` to 0, so the lookup itself is not
restricted by FS-3.4.

### Behaviour

- **FS-4.1** Once the search path is built, the engine looks up `gfx/pop.lmp` by FS-3,
  with the shareware restriction of FS-3.4 off, so a loose `id1/gfx/pop.lmp` counts.
- **FS-4.2** If `gfx/pop.lmp` is not found, the game is shareware. If it is found, its first 256
  bytes, read as 128 big-endian 16-bit values, must equal the 128 values of the `pop` table in
  `common.c`. If they do, the game is registered. If they do not, the engine stops with the fatal
  error `Corrupted data file.`. A `gfx/pop.lmp` shorter than 256 bytes is the same error: id's code
  compares whatever the short read left in its uninitialised buffer, which is undefined, and this
  spec fixes the answer as the mismatch.
- **FS-4.3** A shareware game that is marked as modified (by PAK-4.2, `-game` or `-path`)
  stops with the fatal error `You must have the registered version to use modified games`.
- **FS-4.4** After the check, FS-3.4 applies to every lookup in a shareware game and to
  none in a registered one.
- **FS-4.5** A registered game sets the setting `registered`, `{"registered","0"}` in
  `common.c`, to 1: `COM_CheckRegistered` ends with `Cvar_Set ("registered", "1")`, and QuakeC
  reads it with `cvar ("registered")`, as `trigger_onlyregistered` and the start map's episode
  gates do. A shareware game leaves it 0.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `FS_POP_PATH` | `gfx/pop.lmp` | `WinQuake/common.c`, `COM_CheckRegistered` |
| `FS_POP_SIZE` | 256 | `WinQuake/common.c`, `sizeof(check)` (128 `unsigned short`) in `COM_CheckRegistered` |
| `FS_POP_TABLE` | 128 16-bit values | `WinQuake/common.c`, `pop` |

### Test vectors

Same build and tree as FS-1: the shareware row of FS-3's table was run with
`static_registered` set to 0 after `COM_InitFilesystem`. FS-4.1 to FS-4.3 need a
`gfx/pop.lmp`; LibreQuake ships one under the GPL (`corpus/manifest.toml`), and the
filesystem's tests in [#42](https://github.com/quakecstudio/editor/issues/42) check it
against these statements.

On 2026-10-16 `qs-vfs` found LibreQuake's `gfx/pop.lmp` (256 bytes in `id1/pak1.pak`)
equal to id's table and reported the game as registered and modified (by PAK-4.2), with
`-basedir` set to the `librequake-lite` asset (`cargo run --release -p qs-vfs --example
walk -- -basedir <asset>`).

## FS-5 The 2021 rerelease's layout

**Source:** none in id's GPL code; the rerelease (KEX) engine is not open source. The
layout below is from these pages, read on 2026-10-16:

- QuakeSpasm, [`Quakespasm.txt`](https://raw.githubusercontent.com/sezero/quakespasm/master/Quakespasm.txt):
  "QuakeSpasm 0.94 has support for playing the 2021 re-release content: Copy the
  quakespasm binary to your rerelease installation and run as you normally do."
- vkQuake, [Play the Quake 2021 Re-release](https://vkquake.com/blog/vkquake-quake-2021-rerelease.html):
  "On Steam, the re-release sits in a `rerelease` folder inside the main Quake directory
  ... That folder has its own `id1` with an updated `pak0.pak`, plus one folder per
  expansion", listing `hipnotic`, `rogue`, `dopa` and `mg1`, each run with `-game`.
- Quakestarter, [Pak Files](https://neogeographica.com/quakestarter_html/other_stuff/pak_files.html):
  "the “id1” folder in the rerelease only contains “pak0.pak” and does not have a
  “pak1.pak”", and, as of April 2022, Steam and GOG sell the original and the rerelease,
  while Xbox Game Pass, the Epic Games Store and the closed Bethesda store sold only the
  rerelease.
- QuakeSpasm commit [3af9ad4](https://code.idtech.space/fte/quakespasm/commit/3af9ad4e044b7d0692e24964872197d4e81d641b),
  "2021 rerelease support: read the localization file from QuakeEX.kpf", whose README
  change calls `QuakeEX.kpf` "actually a zip file" and opens it as
  `<basedir>/QuakeEX.kpf`.
- Steam guide [[2021 Re-Release] Make your own mod](https://steamcommunity.com/sharedfiles/filedetails/?id=2635180062):
  the rerelease also treats folders in `%userprofile%\saved games\Nightdive Studios\Quake\`
  as game directories.

The real-install runs of P1-30
([#277](https://github.com/quakecstudio/editor/issues/277#issuecomment-6222650777), macOS, Justin's
GOG Quake Enhanced, from main at `5dbf5a3` on 2026-10-16) confirm this layout:

- The rerelease is the install folder itself.
- Its `id1` holds `pak0.pak` (1282 entries) and no `pak1.pak`.
- `-game hipnotic`, `rogue`, `dopa` and `mg1` each load over it.
- `QuakeEX.kpf` is in the base directory.

Steam's `rerelease` folder and runs on Windows and Linux were not checked.

### Behaviour

- **FS-5.1** A rerelease install is a base directory of its own: on Steam it is the
  `rerelease` folder inside the original install, and elsewhere (GOG's Quake Enhanced, Epic,
  Game Pass) it is the game's install folder. Its `id1` holds `pak0.pak` and no `pak1.pak`.
- **FS-5.2** The rerelease's game directories (`id1`, `hipnotic`, `rogue`, `dopa`, `mg1` and any
  others it ships) are searched by FS-1 and FS-3 unchanged. The rerelease folder is the base
  directory and `-game` chooses the expansion, as QuakeSpasm and vkQuake run them.
- **FS-5.3** `QuakeEX.kpf` in the rerelease base directory is a zip archive (it holds the
  localization strings, such as `localization/loc_english.txt`, that the rerelease's
  progs and maps refer to). It is not an element of the search path: FS-3 never finds a
  file inside it.
- **FS-5.5** A member of `QuakeEX.kpf` is read as QuakeSpasm's miniz reads it (`mz_zip_reader_init`,
  `mz_zip_reader_extract_file_to_heap` with flags 0, PKWARE APPNOTE 6.3.3):
  - The end of central directory record is found in the file's last 22 bytes plus its comment, at
    most 65535. A file shorter than the record is no zip.
  - An archive on another disk than 0, unless both disk numbers are 1, or with entries on other
    disks is refused (`MZ_ZIP_UNSUPPORTED_MULTIDISK`). So is one whose central directory is smaller
    than its records.
  - The central directory lists each member's name, flags, method, CRC-32, sizes and local header
    offset.
  - A member is found by its exact name, else the first whose name matches ignoring ASCII case
    (`MZ_TOLOWER`, no `MZ_ZIP_FLAG_CASE_SENSITIVE`).

  The checks on a member are, in order:
  - One of no compressed bytes is empty, before any other check ("A directory or zero length file").
  - An encrypted (flag bit 0 or 6) or patch (bit 5) member is refused.
  - Otherwise it is read past its local header, stored (method 0) or deflated (8), to its stated
    size. Its bytes must have its stated CRC-32 (`MZ_ZIP_CRC_CHECK_FAILED`).

  A zip64 archive or member, another method, a central directory outside the file or ending early, a
  bad local header, or a member shorter than its compressed size or inflating to another size is an
  error. QuakeC Studio's reader is `qs_vfs::zip`, which the corpus tooling's zip downloads share.
- **FS-5.4** QuakeC Studio does not model the KEX engine's per-user game directories
  (`Saved Games\Nightdive Studios\Quake`); the rerelease engine is a compile target only
  (ENG-8), and the search path is the one id's engine builds.

## FS-6 Recognising an install

**Source:** none in id's GPL code; id's engine is given its base directory and never looks
for one. How the stores lay out the game is in FS-5 and in
[`../game-data.md`](../game-data.md). The published sizes and checksums below come from
these pages, read on 2026-10-16:

- Debian's game-data-packager,
  [`data/quake.yaml`](https://salsa.debian.org/games-team/game-data-packager/-/raw/master/data/quake.yaml):
  `id1/pak0.pak` 1.01 and 1.06, `id1/pak1.pak`, `hipnotic/pak0.pak`, the three
  `rogue/pak0.pak` releases, the 2016 `dopa` episode and the rerelease's `mg1/pak0.pak` of
  496,862,633 bytes.
- The Quake Wiki, [pak0.pak](https://quakewiki.org/wiki/pak0.pak) and
  [pak1.pak](https://quakewiki.org/wiki/pak1.pak), which give the same values for `id1`
  and say pak0.pak 1.06 is shared by "Registered Version 1.06 Shareware Version 1.06 Steam
  Release".
- The Internet Archive's [Quake 2021 Patches](https://archive.org/details/q2021p), whose
  "Re-release Hashes" give the rerelease's `id1`, `hipnotic`, `rogue`, `dopa`, `mg1` and
  `q64` archives of one update.
- [RFC 1321](https://www.rfc-editor.org/rfc/rfc1321.txt), the MD5 algorithm.
- Ironwail's [`Quake/steam.c`](https://github.com/andrei-drexler/ironwail/blob/master/Quake/steam.c),
  `ChooseQuakeFlavor`: "Original version can't be played on OS's with case-sensitive file
  systems (due to id1 being named "Id1" and pak0.pak "PAK0.PAK")", the case Steam's
  original install uses.
- innoextract's [manual](https://constexpr.org/innoextract/innoextract.1): "`{app}` is
  expanded to `app`", so an extracted GOG installer has the game in an `app` folder.

The rerelease's archives change with its updates (the two `mg1` rows are two of them), so the table
cannot list every rerelease file; FS-6.3 makes an unlisted one an ordinary result. The P1-30 runs
([#277](https://github.com/quakecstudio/editor/issues/277#issuecomment-6222650777), macOS, from main
at `5dbf5a3` on 2026-10-16) recognised Justin's two GOG installs:

- The innoextract one has the original game in `app`. Its `PAK0.PAK` (1.06) and `PAK1.PAK` are known
  by checksum, and the edition is Registered.
- The Quake Enhanced folder has the original game in `dos` and the rerelease at its root. The
  editions are Registered and Rerelease.

Steam's layout and runs on Windows and Linux were not checked.

### Behaviour

- **FS-6.1** A folder is a base directory when it holds `id1` and `id1` holds `pak0.pak`,
  both names matched as FS-3.7 matches them (Steam's original install writes `Id1` and
  `PAK0.PAK`). A base directory that holds `QuakeEX.kpf` (FS-5.3) is a rerelease;
  otherwise it is the original game, and its `rerelease` folder, when that is a base
  directory, is the rerelease of the same install (FS-5.1). Every other directory of a base
  that holds `pak0.pak`, `progs.dat` or `csprogs.dat`, or a `maps`, `progs`, `gfx` or `sound`
  folder with something in it, is one of its game directories, so a mod of loose files is one:
  Ironwail's rule for its Mods menu, `Modlist_Check` in `Quake/host_cmd.c`
  (andrei-drexler/ironwail@08d578136ff43d7d1ef38e636dfbfd3e844be7cd). A folder the user chooses is also
  accepted when its `app` folder is a base directory, which is where innoextract writes a
  GOG installer's files, and it is a steamcmd download when it holds
  `steamapps/appmanifest_2310.acf`.
- **FS-6.2** A file is a known file when its size in bytes and its MD5 checksum (RFC 1321)
  both equal one row of `FS_KNOWN_FILES`. Only a file whose size equals some row's size is
  hashed. Where the file sits does not change what it is.
- **FS-6.3** A file that matches no row is not an error. If it loads as a PAK archive (PAK-1, PAK-2)
  it is reported as unrecognised, with its entry count and whether it marks the game as modified
  (PAK-4.2). If it cannot be opened or does not load, it is reported as unusable, with the error.
- **FS-6.4** An install holds:
  - the registered game, when its original base's `id1/pak1.pak` is the known registered `pak1.pak`;
  - the shareware game, when its original base has no `id1/pak1.pak` and its `id1/pak0.pak` is a
    known original `pak0.pak`;
  - the rerelease, when its rerelease base's `id1/pak0.pak` is known or unrecognised, not unusable.
- **FS-6.5** An install whose original base has no `id1/pak1.pak` reports `id1/pak1.pak`
  as missing. An install with a rerelease and no original base reports the original game's
  `id1/pak0.pak` and `id1/pak1.pak` as missing, since the rerelease's `id1` holds only its
  own `pak0.pak` (FS-5.1); this is what the Epic Games Store and Game Pass sell.
- **FS-6.6** A rerelease base directory (one that holds `QuakeEX.kpf`) whose `dos` folder, matched
  as FS-3.7 matches names, is a base directory has that folder as the original game of the same
  install, with its own `id1` and game directories by FS-6.1. GOG's Quake Enhanced (product
  `1739637082`) installs this way:
  - The rerelease is at the top, beside `goggame-1739637082.info`: `QuakeEX.kpf`, `id1`, `hipnotic`,
    `rogue`, `dopa`, `mg1`, `mg3` and `ctf`.
  - The original DOS game is in `dos`. `dos/id1/PAK0.PAK` is 18,689,235 bytes and `dos/id1/PAK1.PAK`
    is 34,257,856 bytes (the 1.06 `pak0.pak` and the registered `pak1.pak` of `FS_KNOWN_FILES`).
    Beside them are `dos/hipnotic/pak0.pak` and `dos/rogue/pak0.pak`.

  No published source gives this layout; it was read from Justin's GOG install on 2026-10-16,
  [#277](https://github.com/quakecstudio/editor/issues/277#issuecomment-6221264809).
- **FS-6.7** The user may choose a folder that FS-6.1 does not accept but that holds what makes a
  game directory (FS-6.1). It is taken as a game directory, and the folder above it is examined in
  its place by FS-6.1. So choosing `id1`, or a mission pack's folder, finds the install it belongs
  to. The folder above is found with links resolved. When it is named `rerelease` (matched as FS-3.7
  matches names) and the folder above that is accepted by FS-6.1, that folder is the install, so the
  `id1` of a Steam install's `rerelease` finds the original game too (FS-5.1). No other folder is
  looked at, and only such a folder is looked above. This is this project's own rule; id's engine is
  given its base directory and never asked to find one. It was added on 2026-11-20 because the
  system's folder dialog opens where the last one was left, which after a project is made beside the
  game is often inside `id1`.
- **FS-6.8** An add-on a project names (PRJ-2.14) is the base's game directory of that name, matched
  as FS-3.7 matches it. One of the add-ons published in a `pak0.pak` (`hipnotic`, `rogue`, `dopa`,
  `mg1`, `mg3`, `ctf` and `q64`) is found only with its `pak0.pak`. A folder of that name with loose
  files alone (FS-6.1) holds what some mod left there, not the add-on. This is this project's own
  rule.

### Constants

The `hexen2` rows are Hexen II's, from H2-9.3.

`FS_KNOWN_FILES`, every file FS-6.2 identifies:

| File | Size | MD5 | Release | What it is |
| --- | --- | --- | --- | --- |
| `id1/pak0.pak` | 18,689,235 | `5906e5998fc3d896ddaf5e6a62e03abb` | original | Quake 1.06 episode 1, shared by the shareware and registered game |
| `id1/pak0.pak` | 18,276,119 | `85fc9cee2035b66290da1e33be2ac86b` | original | Quake 1.01 episode 1 |
| `id1/pak1.pak` | 34,257,856 | `d76b3e5678f0b64ac74ce5e340e6a685` | original | Quake registered, episodes 2 to 4 |
| `hipnotic/pak0.pak` | 35,527,205 | `0ab83681aaf841c4320269e02941a14a` | original | Mission pack 1, Scourge of Armagon |
| `rogue/pak0.pak` | 37,875,279 | `c38a4e04219c317cd1b02f386bdfe11f` | original | Mission pack 2, Dissolution of Eternity (mission packs CD) |
| `rogue/pak0.pak` | 37,875,279 | `f8898a483b131de21581656c94f3c1a4` | original | Mission pack 2 (its own CD) |
| `rogue/pak0.pak` | 37,875,279 | `f71428763229bdb373f00a547296efe3` | original | Mission pack 2 (Steam and GOG) |
| `dopa/pak0.pak` | 18,556,973 | `607a5d9f0fc778cad37889a093dc593e` | original | Episode 5, Dimension of the Past (2016) |
| `id1/pak0.pak` | 179,618,935 | `457d9221804b0346fd8f42923b2a7879` | rerelease | Rerelease base game |
| `hipnotic/pak0.pak` | 79,912,030 | `f8b8700e9eed54d521618574d9b690e9` | rerelease | Rerelease mission pack 1 |
| `rogue/pak0.pak` | 44,484,697 | `54e3e4fbce74232618a632b7440c05de` | rerelease | Rerelease mission pack 2 |
| `dopa/pak0.pak` | 40,557,898 | `1e91e104a16cc0fdd53f6b7ce37005e0` | rerelease | Rerelease episode 5 |
| `mg1/pak0.pak` | 496,862,633 | `0aff296d1ec3b9b70e67ce84c60a0d13` | rerelease | Rerelease episode 6, Dimension of the Machine (2021) |
| `mg1/pak0.pak` | 760,108,744 | `21ff64bc11548c28f1ea03e48eb97a82` | rerelease | Episode 6 (a later update) |
| `q64/pak0.pak` | 101,636,600 | `20eb6f63a2ef3f8a763b03dbdb1a33b1` | rerelease | Quake 64 |
| `data1/pak0.pak` | 22,704,056 | `c9675191e75dd25a3b9ed81ee7e05eff` | hexen2 | Hexen II 1.11 |
| `data1/pak1.pak` | 75,601,170 | `c2ac5b0640773eed9ebe1cda2eca2ad0` | hexen2 | Hexen II 1.11 |
| `data1/pak2.pak` | 17,742,721 | `99e0054861e94f66fc8e0e29416859c9` | hexen2 | Hexen II OEM (Matrox m3D bundle) 1.10 |
| `portals/pak3.pak` | 49,089,114 | `77ae298dd0dcd16ab12f4a68067ff2c3` | hexen2 | Portal of Praevus expansion pack |
| `hw/pak4.pak` | 10,780,245 | `88109ee385d9723ac5f1015e034a44dd` | hexen2 | HexenWorld 0.14 to 0.15 |
| `data1/pak0.pak` | 27,750,257 | `8e598d82bf53436ed7a0e133aa4b9f09` | hexen2 | Hexen II demo 1.11 |
| `data1/pak0.pak` | 22,720,659 | `8c9c6118117baca7b9349d477403fcc0` | hexen2 | Hexen II OEM (Matrox m3D bundle) 1.10 |
| `data1/pak0.pak` | 21,714,275 | `b53c9391d16134cb3baddc1085f18683` | hexen2 | Hexen II CD 1.03 |
| `data1/pak1.pak` | 76,958,474 | `9a2010aafb9c0fe71c37d01292030270` | hexen2 | Hexen II CD 1.03 |
| `data1/pak0.pak` | 23,537,707 | `208643a09193dafbca4b851762479438` | hexen2 | Hexen II demo 0.42 |
| `data1/pak0.pak` | 22,719,295 | `0477d62752fb6164a1761fa65b4dc384` | hexen2 | Hexen II OEM (Matrox m3D) 1.08 |
| `data1/pak2.pak` | 17,739,969 | `404a93061049d09a82f609323f2695ae` | hexen2 | Hexen II OEM (Matrox m3D) 1.08 |
| `hw/pak4.pak` | 10,678,369 | `c311a30ac8ee1f112019723b4fe42268` | hexen2 | HexenWorld 0.11 |
| `hw/pak4.pak` | 3,357,888 | `7708da4323f668cf9c71f99315704baa` | hexen2 | HexenWorld 0.09 |

### Test vectors

No game data is available to tests (LIC-4), so `qs-install`'s tests identify stand-in PAK
archives against rows made from their own sizes and checksums, and check that the table
above and the code's table agree row for row. The MD5 code is checked against RFC 1321's
test suite (appendix A.5).

## FS-7 The game that FTE plays

**Source:** `engine/common/fs.c`, `FS_ReadDefaultManifest`, `FS_GenerateLegacyManifest`,
`FS_DirHasGame`, `FS_Manifest_ReadMem`, `FS_Manifest_ParseTokens`,
`FS_Manifest_SetDefaultSettings`, `FS_GamedirIsOkay` and the table `gamemode_info`
(fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`).

FTE plays many games. A *manifest* says which one a base directory has: the folders it is in and the
settings it starts with. FTE knows the manifests of the usual games by heart.

### Behaviour

- **FS-7.1** The manifest is the first of these that there is:
  1. The file that `-manifest` names.
  2. The game that an option names (FS-7.2).
  3. `fteqw.fmf` of the base directory.
  4. `default.fmf` of the base directory.
  5. The game that the files of the base directory tell (FS-7.3).
  6. An empty manifest, which has no folder.
- **FS-7.2** The option is `-` and the short name of a game, such as `-rogue`. When two are given, the
  one that comes first in FTE's table is taken. The manifest is `default.fmf` when that file is for
  the same game, and FTE's own otherwise.
- **FS-7.3** Each game has a few files that tell it. The game is the first in FTE's table with one of
  its files in the base directory, in any case. The constants below have the files.
- **FS-7.4** A manifest is lines of words. Comments start with `//` or are between `/*` and `*/`. A
  word in double quotes may hold spaces, and two double quotes in it are one. The first word of a
  line is what it sets, in any case, and a `*` before it is passed over:

  | First word | What it sets |
  | --- | --- |
  | `ftemanifest`, `ftemanifestver` | The version of the manifest |
  | `game` | The short name of the game; `quake` with no such line |
  | `name` | The game's name for a person |
  | `protocolname` | The name that servers and clients look for each other by |
  | `defaultexec` | The console commands the game starts with |
  | `basegame` | A folder of the game's own (FS-7.5) |
  | `gamedir` | A folder of a mod (FS-7.5) |
  | A word starting with `-` | One more command that the game starts with, without the `-` |
  | `bind`, `set`, `seta`, `alias`, or a word starting with `+` | One more command that runs after `default.cfg` |

  Lines about downloads, updates and the window are passed over. So is `mainconfig`, which names the
  file that FTE saves settings in, because the host saves them in its own (FTEBI-53.9). Another word is unknown. It makes a
  manifest below version 2 no manifest at all, and from version 2 only the line is lost.

  What the manifest leaves out is then taken from the game of its short name. Its own folders are
  taken when it names no folder with `basegame`. A manifest whose file is not called `default.fmf` has
  the name of its file until a line gives it another. A manifest of white space is no manifest.
- **FS-7.5** `-basegame`, `-game` and `+gamedir` add folders to the manifest, in that order, each as
  often as it is given. `-basegame` adds a folder of the game's own, and the other two a mod's. These
  rules hold for every folder:
  - A folder that is there already is not added again. When a mod's folder is added as one of the
    game's own, it becomes one and keeps its place.
  - There are at most 8.
  - A `/` first means that `quakespasm.pak` belongs to the folder (FS-8.7).
  - A `*` first means that nobody else is told of the folder (FS-7.6), and the files are the
    same. `*` alone is the base directory's packs (FS-8.8).
  - The rest is the name of one folder. FTE refuses a name that is empty, starts with `.`, or has
    `..`, `"`, `:`, `/`, `\`, `$` or an end of line in it. It also refuses names that start with
    `downloads`, `docs`, `help`, `bin` or `lib`, in any case.
- **FS-7.6** Other computers are told one folder: the last one added that has no `*`. New files are
  written in the last folder of all. The folder is made when it is not there.
- **FS-7.7** The game is registered when `gfx/pop.lmp` is on the search path, whatever it holds.
  Unlike FS-4, the file is not compared with anything.
- **FS-7.8** QuakeC Studio does not do these things that FTE does, because the base directory is
  always given and nothing is downloaded:
  - It does not guess the game from the name of the program.
  - It does not look for a manifest inside the program's own file.
  - It does not search for an install of the game, or for the `steam:` folders of a manifest.
  - It has no second folder in the user's home.
  - It does not download packages, and knows none of FTE's package manager.
  - It does not have the rows of games that are not QuakeC's: Quake II, Quake III and those after
    them.

### Constants

The games of FTE's table, in its order, with the files that tell them:

| Option | Files that tell it | Folders |
| --- | --- | --- |
| `-quake_rerel` | `QuakeEX.kpf` | `id1`, `*fte` |
| `-quake` | `id1/pak0.pak`, `id1/quake.rc` | `id1`, `qw`, `*fte` |
| `-afterquake` | `id1/pak0.pak`, `id1/quake.rc` | `id1`, `qw`, `*fte` |
| `-netquake` | `id1/pak0.pak`, `id1/quake.rc` | `id1` |
| `-spasm` | `quakespasm.pak` | `/id1` |
| `-fitz` | `id1/pak0.pak`, `id1/quake.rc` | `id1` |
| `-tenebrae` | `tenebrae/Pak0.pak`, `id1/quake.rc` | `id1`, `tenebrae` |
| `-ezquake` | `id1/pak0.pak`, `id1/quake.rc` | `id1`, `qw`, `*ezquake` |
| `-hipnotic` | `hipnotic/pak0.pak`, `hipnotic/gfx.wad` | `id1`, `qw`, `hipnotic`, `*fte` |
| `-rogue` | `rogue/pak0.pak`, `rogue/gfx.wad` | `id1`, `qw`, `rogue`, `*fte` |
| `-dopa` | `dopa/pak0.pak` | `id1`, `qw`, `dopa`, `*fte` |
| `-mg1` | `mga/pak0.pak` | `id1`, `qw`, `mg1`, `*fte` |
| `-quoth` | `quoth/pak0.pak` | `id1`, `qw`, `quoth`, `*fte` |
| `-nehahra` | `nehahra/pak0.pak` | `id1`, `qw`, `nehahra`, `*fte` |
| `-librequake` | `lq1/pak0.pak`, `lq1/gfx.pk3`, `lq1/quake.rc` | `lq1` |
| `-portals` | `portals/hexen.rc`, `portals/pak3.pak` | `data1`, `portals`, `*fteh2` |
| `-hexen2` | `data1/pak0.pak` | `data1`, `*fteh2` |
| `-halflife` | `valve/liblist.gam` | `valve` |
| `-gunman` | `rewolf/liblist.gam` | `rewolf` |
| `-halflife2` | `hl2/gameinfo.txt` | `hl2`, `hl2mp` |
| `-gmod9` | `gmod9/gameinfo.txt` | `css`, `hl2`, `hl2mp`, `gmod9` |

## FS-8 The search path that FTE builds

**Source:** `engine/common/fs.c`, `FS_AddDataFiles`, `FS_AddSingleDataFile`, `FS_AddPathHandle`,
`FS_AddGameDirectory` and `FS_LoadWildDataFiles`, `engine/common/fs_pak.c`, `FSPAK_LoadArchive`, and
`engine/common/fs_zip.c`, `FSZIP_LoadArchive`
(fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`).

What is added later is searched first, as in id's engine (FS-1).

### Behaviour

- **FS-8.1** These are added, in this order:
  1. `QuakeEX.kpf` of the base directory.
  2. The game's own folders, in the order of the manifest.
  3. The mods' folders, in the order of the manifest.
- **FS-8.2** A folder's packs are added before the folder. So a loose file hides the same file in the
  packs of its folder. This is the other way round from id's engine.
- **FS-8.3** The packs of a folder are added in this order, each once:
  1. The packs that the file `pak.lst` names, in its order. They are words, or names in double quotes,
     and `//` starts a comment. A name that FS-9.2 refuses is passed over. This is not FTE's: there
     a list can name a pack outside the folder, as `../x.pak` does.
  2. For each kind of pack, `pak0`, `pak1` and so on, until one is missing or cannot be read.
  3. For each kind of pack, all the others in the order of their letters, in any case. One that could
     not be read in step 2 is tried again here.

  A pack is searched for packs too, by the same rules.
- **FS-8.4** The kinds of pack are told by the end of the name, in any case. Their order is `pak`,
  `pk3`, `pk4`, `pkz`, `pkx`, `iwd`, `kpf`, then `pk3dir`. `pak` is an archive of PAK-7, and `pk3dir`
  a folder. The others are zip files. A name that starts with `.` is no pack.
- **FS-8.5** A zip gives its files in small letters, with `/` between folders. A name is in UTF-8 when
  the zip says so, and in the characters of IBM's code page 437 otherwise. These files in it are left
  out: one that is encrypted, one that is a patch, and one packed in another way than as it is or
  with deflate.

  A file in a zip was written at the time that one of these gives, the first that is there: the time
  of Unix in its extra fields (`0x5455`), that of NTFS in them, and its date and time by the clock on
  the wall of the one who made the zip.

  A pack that cannot be read is left out, and FTE says so: `%s is not a pak` or
  `Failed opening zipfile "%s" corrupt?`.

  There are four differences on purpose:
  - FTE loses count of the files when a zip has a name in UTF-8, and refuses most such zips. This is
    a mistake in FTE, and QuakeC Studio reads them.
  - FTE also reads zip64 files, files in several parts, FTE's own encryption, and files packed with
    deflate64 or bzip2. QuakeC Studio does not.
  - When a file has both the times of Unix and of NTFS, FTE takes the one that stands last. They
    are the same moment.
  - FTE reads the month of the clock on the wall as the one after it. This is a mistake in FTE.
- **FS-8.6** QuakeC Studio looks for packs in packs 8 deep. FTE has no limit, and never comes to the
  end of a pack that holds itself.
- **FS-8.7** For a folder that `quakespasm.pak` belongs to (FS-7.5), that pack of the base directory
  is added after the folder's `pak0` and before its `pak1`.
- **FS-8.8** For the folder `*`, the packs of the base directory are added, but not the base directory
  itself.

## FS-9 Finding a file as FTE does

**Source:** `engine/common/fs.c`, `FS_FLocateFile` and `FS_GetCleanPath`
(fte-team/fteqw@`f937b9d88f71fc4429db5fe56c6a98d922711b2e`).

### Behaviour

- **FS-9.1** Names match in any case, in packs and in folders. When a pack has two files of one name,
  the first is taken.
- **FS-9.2** A name is cleaned first. `\` becomes `/`, and a `/` after another is dropped. The name is
  refused, and so not found, in any of these cases:
  - It is empty, or starts with `/` or `\`.
  - It has a `:` in it.
  - A part between two `/` starts with a `.`, with or without spaces before it.
  - A part is only spaces.
- **FS-9.3** The elements of the search path are asked in their order, and the first that has the file
  gives it.
- **FS-9.4** A file in a zip may be a link, as Unix has them. The zip says so in the file's mode. The
  text of the link is the name of another file, and `\` in it becomes `/`:
  - A name that starts with `/` is taken from the top of the search path.
  - Any other name is taken from the folder of the link. Each `../` at its start goes one folder up,
    and there is no file above the top.

  That file is then looked for on the whole search path. A link of 128 bytes or more is an ordinary
  file. After four links the next one is an ordinary file too.
- **FS-9.5** The depth of a file is the number of game folders that are asked before it is found,
  the one that has it included. Packs do not count. When the game's own folders are level, those of
  them that come after the first one asked add nothing. FTE uses the depth to choose between two
  files, such as `progs.dat` and `qwprogs.dat`.
