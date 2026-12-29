# qs-templates

Makes a new project. You pick a game or an add-on, and get a mod that builds and plays at once.

The code is id's own QuakeC, under the GPL. It is not in the app. It is fetched from GitHub when you make the project,
always from the same commit, and each file is checked against its SHA-256 before anything is written.

- **Layer:** L5 commands.
- **Spec sections:** none of its own. The project file is in [`project-file.md`](../../docs/spec/project-file.md), and the
  tests that a new project has are in [`qc-tests.md`](../../docs/spec/qc-tests.md) and
  [`scenario.md`](../../docs/spec/scenario.md).

| `Template` | What you get | From |
| --- | --- | --- |
| `Id1` | The original game's code | `id-Software/Quake-Tools`, `qcc/v101qc` |
| `Rerelease` | The code of the 2021 rerelease | `id-Software/quake-rerelease-qc` |
| `Hipnotic`, `Rogue`, `Mg1`, `Mg3`, `Ctf` | The code of one of the rerelease's add-ons. Your mod is played over that add-on | The same |
| `QuakeWorld`, `Hexen2` | An empty project for that game | Nothing is fetched |

The command is `project.new`. In a terminal, it is `quakec-ide new`.

## What is added to id's code

- `quakec.toml`, which says how to compile the mod and for which game.
- `.gitignore`, which leaves out `build/`.
- `tests.qc` and `tests/start.scenario`: one small test of each kind, to copy from.
- `COPYING` and `NOTICE.md`: the license, and where the code came from.

`Mg3` uses names before it declares them, so its `progs.src` also gets `#pragma autoproto`.

## Where things are

`lib.rs` has everything but the lists of files, which are in `files.rs` with their SHA-256. The files come through the
trait `Fetch`. `GitHub` downloads them, and `Folder` reads a copy on your disk.

## Tests

The tests here use small made-up files. In CI, a project is made from each template, built and tested with real ones.
