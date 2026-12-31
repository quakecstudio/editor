# ADR-0037: Carry the game and its engine through every layer as one GameProfile

- **Status:** Accepted
- **Date:** 2026-12-30
- **Decided by:** Justin Plock, 2026-12-30, choosing option A
- **Issue:** [#1542](https://github.com/quakecstudio/editor/issues/1542) (L-288); carried out with [#1545](https://github.com/quakecstudio/editor/issues/1545) to [#1549](https://github.com/quakecstudio/editor/issues/1549) (P8-01 to P8-05)
- **Requirements:** ENG-2, ENG-15

## Question

How does each layer learn which game a program is for and which engine plays it?

## Context

Justin, 2026-12-30, of PR 1540: "there should be a single game selection and profile that is
threaded through all the layers, reusing code whenever possible but still supporting vanilla (id
engine), quakeworld, quakespasm, uHexen (Hexen II) and FTE". Issue #1542 states the design that
this ADR records.

A game and an engine are two different things. The game is Quake, QuakeWorld or Hexen II, and it
decides the program's layout and the rules of play. The engine is the program that a modder's
players run, such as FTEQW. It decides the instructions, the builtins and the limits. FTEQW plays
all three games, so neither one gives the other.

Before this ADR four types held parts of the answer. `Game` was in L0, `OpcodeSet` was in L0,
`EngineProfile` was in L1 and `Engine` was in L3. No layer saw all of them.

ADR-0033 made `Game` the one list of games. It said nothing of engines.

## Verified premises

Run on main at `254c336b0`.

| Premise | How it was checked | Result |
| --- | --- | --- |
| The engine was chosen apart from the project | `git grep -n "EngineProfile::Id" -- crates/qs-game` | `crates/qs-game/src/load/server.rs:213` set `Id` for every project, so one for vkQuake was played with id's limits |
| FTEQW with QuakeWorld or Hexen II could not be written | `Engine::of` in `crates/qc-engines/src/lib.rs`, and ENGT-3.15 | Both games gave their own engine "whatever its target" |
| FTEQW has a table of its own for each game | `PR_ResetBuiltins` in `engine/server/pr_cmds.c` of the pinned `fte-team/fteqw` | It installs the game's numbers first, and then the extensions whose number is still empty (ENGT-3.18) |
| How many places name a value of the two types that go | `git grep -E "EngineProfile::"` and `git grep -E "OpcodeSet::"` over `crates`, `apps`, `xtask` and `fuzz` | 146 lines in 15 files, and 85 lines in 33 files |
| `Engine` can move to L0 | The move, then `cargo xtask layers` | It passes. `Engine` depends on nothing |

## Options

| Option | Consequences |
| --- | --- |
| A. One `GameProfile` in L0, made of a `Game` and an `Engine` | `Engine` moves from qc-engines to qc-progs. A pair that no engine plays cannot be made. What a pair decides is a method on it. `EngineProfile`, `OpcodeSet` and `Engine::of` go. |
| B. Keep the four types and make each from the one above it | Each layer still has its own list of engines, and a new engine is added to each. The lists can disagree, as the first premise shows. |
| C. One list of eleven values, such as `FteqwHexen2` | A pair cannot be wrong. But most code asks only for the game, and would name up to seven values for Quake. |

## Decision

Option A.

- `qc_progs::Engine` is the one list of engines, beside `qc_progs::Game`, the one list of games.
- `qc_progs::GameProfile` has one of each. `GameProfile::new` refuses a pair that no engine plays,
  with an error that names both (ENGT-3.16).
- What depends on the pair is a method on `GameProfile`, whose `match` names every engine. These
  are the instructions, the number of builtins, the runaway count, the sizes of an angle, a
  coordinate, a message and a precache list.
- A crate that needs a type of its own makes it `From<GameProfile>`, as `BuiltinSet` in qc-builtins.
- A module's profile is its game on its target's engine. When that engine does not play the game,
  it is the game on the game's own engine (ENGT-3.17). Justin accepted this on the condition that
  the game runs as the user intended. So a project whose target does not play its game has a
  warning that names the engine used instead (ENGT-3.19).
- The host is given `--definition <game>` and `--engine <engine>`. The engine is named by its id
  (ENGT-3.13). A project file's `target` has no name for QuakeWorld's server or uHexen2, so its
  names would not do.
- DarkPlaces and KEX are engines to compile for (ENG-8). Their profiles have Vanilla's values.

## Consequences

- A project for vkQuake is played with vkQuake's limits, and a QuakeWorld or Hexen II project for
  FTEQW is checked against FTEQW's builtins and played with its instructions.
- `scripts/game-seam.py --check` refuses a branch on an engine or a profile that a new engine would
  pass silently, as it does for a game (#1549).
- A running game is not reloaded when the project changes to another engine. The message asks to
  play it again.
- The default protocol and the default look stay the same for each game. `--protocol` and `--look`
  still replace them.
- FTEQW's own builtins and physics are answered in Phases 9 and 10. Until then FTEQW's profile
  answers its game's own builtins. Those phases add the comparison with FTE's own server for the
  three games.
- P8-06 and P8-07 find the engine that an installed mod was made for. P8-08 to P8-10 make one
  physics frame of the three.

## Links

- Issue #1542 and its pull request.
- Related ADRs: ADR-0004, ADR-0017, ADR-0033, ADR-0034.
- Sources: [`docs/spec/engine-targets.md`](../spec/engine-targets.md) (ENGT-3), and
  `engine/server/pr_cmds.c` of `fte-team/fteqw` at the commit that
  [`docs/porting.md`](../porting.md#upstreams) pins.
