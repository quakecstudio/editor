# qc-engines

What each Quake engine can do. A mod is written for one engine, and engines differ in the functions that they offer
and in how big a map can be. This crate knows both, so that the editor can warn you before the game fails.

The engines are id's Quake (`Vanilla`), QuakeSpasm, Ironwail, vkQuake, FTEQW, DarkPlaces, and KEX, which is the 2021
rerelease.

- **Layer:** L3 semantics.
- **Spec sections:** [`engine-targets.md`](../../docs/spec/engine-targets.md), and BUDGET-3.1 of
  [`budget.md`](../../docs/spec/budget.md).

## What you can ask

- **Which builtins does an engine have?** A builtin is a function of the engine, which QuakeC declares by number, as
  `= #25`. `EngineBuiltins::list` gives them for a game on an engine (`GameProfile`), for server, client or
  menu code. An engine that has no list for a kind of code is not checked.
- **Does this module call one that its engine lacks?** `EngineBuiltins::missing` gives the warning `W0311` for each
  call.
- **How much can a map or a model hold?** `limits.rs` and `model_limits.rs` have each limit, and what the engine does
  past it.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `EngineBuiltins` and `Builtin` |
| `layer.rs` | The lists that each engine's own list is made of |
| `unloadable.rs` | Whether an engine can load a program at all |
| `tables.rs` | The lists of builtins. A program writes this file, so do not edit it |
| `games.rs` | The builtins of QuakeWorld and Hexen II |
| `check.rs` | `EngineBuiltins::missing`, and which builtin a name in the code stands for |
| `limits.rs`, `model_limits.rs` | The limits for maps and for models |

## Where the lists come from

`cargo xtask engines` reads the lists from the engines' own files and writes `tables.rs`. [`sources.toml`](sources.toml)
names the exact version of each file:

| Source | File | License (repository) |
| --- | --- | --- |
| `fteqw` | `fte-team/fteqw`, `quakec/menusys/fteextensions.qc` | GPL-2.0, no header in the file |
| `darkplaces` | `DarkPlacesEngine/darkplaces`, `dpdefs/dpextensions.qc` | GPL-2.0, no header in the file |
| `darkplaces-client` | `DarkPlacesEngine/darkplaces`, `dpdefs/csprogsdefs.qc` | GPL-2.0, no header in the file |
| `darkplaces-menu` | `DarkPlacesEngine/darkplaces`, `dpdefs/menudefs.qc` | GPL-2.0, no header in the file |
| `rerelease` | `id-Software/quake-rerelease-qc`, `quakec/defs.qc` | GPL-2.0-or-later, the file's header |
| `quakespasm` | `sezero/quakespasm`, `Quake/pr_cmds.c` | GPL-2.0-or-later, the file's header |
| `quakespasm-rerelease` | `sezero/quakespasm`, `Quake/pr_edict.c` | GPL-2.0-or-later, the file's header |
| `ironwail` | `andrei-drexler/ironwail`, `Quake/pr_cmds.c` | GPL-2.0-or-later, the file's header |
| `vkquake` | `Novum/vkQuake`, `Quake/pr_cmds.c` | GPL-2.0-or-later, the file's header |
| `vkquake-ext` | `Novum/vkQuake`, `Quake/pr_ext.c` | GPL-2.0-or-later, the file's header |

Only facts are taken: numbers, names, parameters and extension names. No code or comment is copied.
[ADR-0014](../../docs/adr/0014-engine-fact-sources.md), [ADR-0015](../../docs/adr/0015-darkplaces-client-menu-fact-sources.md)
and [ADR-0016](../../docs/adr/0016-quakespasm-lineage-fact-sources.md) say why that is allowed. id's own list comes
from [`qc-builtins`](../qc-builtins/README.md).

To change the lists, change `sources.toml` and run `cargo xtask engines`. CI runs it with `--check`, which fails when
`tables.rs` is not what the sources give.

The same command writes `crates/qc-builtins/src/fte/table.rs`, the list that FTEQW looks its builtins up in as a game
runs. Its source is the `[run_time]` table of `sources.toml`, and `--check` covers it too.

## What it does not know

The C files of QuakeSpasm, Ironwail and vkQuake do not give everything. So some of their own builtins have the C
function's name and no parameters.
