# xtask

The project's own tools: every check that CI runs, the comparisons with the original programs, and what writes our
generated files. It is a Rust program, so it works the same on every system.

```bash
cargo xtask help             # every command, with a line about each
cargo xtask help <command>   # its options
```

- **Layer:** tooling. It is never part of the app.
- **Spec sections:** none.

**Words to know.** An **oracle** is an original program, such as id's compiler, that we build and compare ourselves with.
The **corpus** is real mods and maps that we test on. Both are downloaded, checked against a SHA-256, and never committed.

## The one to know

`cargo xtask ci`, or `make ci`, runs what a change must pass before it lands, the quickest checks first. All of them run,
even if one fails. `STEPS` in `ci.rs` is the list. [`docs/ci.md`](../docs/ci.md) says which CI job runs each.

## All the commands

**Checks of the repository.** They are quick, and `ci` runs them all.

| Command | What it checks |
| --- | --- |
| `conventions` | The settings and the code follow [`docs/conventions.md`](../docs/conventions.md) |
| `layers` | No crate uses one from a higher layer |
| `licenses`, `notices` | Each file, and each library that we use, states its license |
| `citations` | Every C function and quotation that we name is in the original source |
| `attribution` | Each picture, font and sound is listed in [`ATTRIBUTION.md`](../ATTRIBUTION.md) |
| `adr` | The decision records have the right form |
| `contrast` | The colours can be read |

**Files that are written for us.** With `--check`, each fails if its file is out of date.

| Command | What it writes |
| --- | --- |
| `commands`, `keymap` | [`docs/commands.md`](../docs/commands.md) and [`docs/keymap.md`](../docs/keymap.md) |
| `engines` | What each engine can do, in `crates/qc-engines/src/tables.rs`, and FTEQW's builtins, in `crates/qc-builtins/src/fte/table.rs` |

`layers --write`, `compatibility` and `level-study --write` write documents too.

**Comparisons with the originals.** They need the network and a C compiler.

| Command | What is compared |
| --- | --- |
| `oracles` | Builds the oracles and tries them out |
| `differential` | Running QuakeC |
| `compiler-diff` | Compiling QuakeC |
| `sim-diff` | The game's server |
| `view-diff` | What the game shows and plays |
| `map-diff`, `light-diff` | Compiling maps |

**The corpus.** `corpus` and `assets` download it. Each command that ends in `-corpus`, and `fteqcc-profile`, puts all of
it through one part of our code, such as the parser.

**The whole product.** Most of these need a game.

| Command | What it does |
| --- | --- |
| `smoke` | Before a release: plays levels, edits a mod and a map, and lets an agent work |
| `bridge-client`, `hexen2-play`, `hexen2` | Talks to the real game program, plays Hexen II, and reads its files |
| `scenario` | Plays one scenario, several times if you ask |
| `offline` | Checks that the app makes no network request on its own |
| `evals` | Gives the agent whole tasks |
| `bench` | Measures speed and memory |
| `fuzz` | Feeds the readers random bytes |

## Where things are

Each command is in the file with its name: `map-diff` is in `map_diff.rs`. The rest is shared:

| Place | What is there |
| --- | --- |
| `main.rs` | The list of commands |
| `exec.rs`, `download.rs` | Running other programs, and downloading. The tests put made-up ones here |
| `repo.rs` | The files of the repository |
| `test_dirs.rs` | A folder of its own for each test, because tests run at the same time |

## Adding a command

1. Write it in a file of its own, with a `main`, and its options as a type for `clap`.
2. Add it to `Task` in `main.rs`, with a comment. The comment is the help text.
3. If every change must pass it, add it to `STEPS` in `ci.rs`.
4. Add it to the list in [`CLAUDE.md`](../CLAUDE.md).
