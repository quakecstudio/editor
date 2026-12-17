# ADR-0034: State each module's game, keep one install per title, and play one module everywhere

- **Status:** Accepted
- **Date:** 2026-12-13
- **Decided by:** Justin Plock, 2026-12-13, choosing option C, New Project listing all four games and a dialog on open
- **Issue:** [#1371](https://github.com/quakecstudio/editor/issues/1371) (L-182)
- **Requirements:** LANG-3, PLAT-2, UI-3, AGT-7

## Question

Where does a project say which game each of its modules plays, which install it plays over,
and which module Play, the tests, the scenarios, the VM runner and the export take?

## Context

Play testing round 5 (2026-12-13) needed `--game` to play a Hexen II project and found that
`quakec-ide test` played another module than the app's Play. Four controls decided what a
project played, each from a different place:

1. A module's game was guessed in six steps (the withdrawn PRJ-3.9): the project's `game`, an
   output named `qwprogs.dat`, `.hc` sources, the built program's header CRC, the first server
   module's, Quake. There was no key to state one module's game, and the CRC step ran after each
   build, so a build could change the game.
2. The install was one setting, `game.folder`, for every game, so with it pointing at Quake a
   Hexen II project said "no Hexen II game here".
3. The module played was the toolbar's picker, kept as the project setting `game.module`
   (L-152), which only the desktop app read; `project.test`, `scenario.run`, `vm.run` and the
   export over the CLI and MCP did not.
4. The words differed: export named a QuakeWorld build's game `original`, while `project.info`
   named its engine QuakeWorld.

Prior art, read in this session:

| Tool | Game or target | Install | What runs | Kept where |
| --- | --- | --- | --- | --- |
| TrenchBroom (manual 2026.2) | Asked when a map is made, written in the map; detected on open, asked when unsure | One path per game in Preferences | An engine profile per game | Game in the file, paths per user |
| Hammer (Source) | A named game configuration per game or mod | In the configuration | The configuration chosen | Per user |
| FTEQW manifests (`.fmf`) | `GAME quake`, "It is NOT recommended to omit this" | Found per known game | The manifest | In the mod |
| Cargo | Explicit targets | None | `default-run` in `Cargo.toml`, `--bin` overrides | In the manifest |
| VS Code, Zed | `launch.json`, `.zed/debug.json` configurations | In the configuration | The configuration picked | In the project |
| Godot | Export presets in `export_presets.cfg` | None | One preset per platform | In the project |
| Roblox Studio | None | None | One list beside Play | Per user |

The common model has three parts:

- The game is written in a project file, not guessed.
- The install is one path per game in the user's settings.
- One choice of what runs is honoured by every way of running, with a default in the project and a
  per-user choice over it.

## Verified premises

| Premise | How it was checked | Result |
| --- | --- | --- |
| No `[[module]]` key stated a game before this change | `rg -n "pub\(crate\) struct ModuleTable" -A20 crates/qc-project/src/manifest.rs` at bb42cb0e | No `game` field; `deny_unknown_fields` refused one |
| Only the desktop app read `game.module` | `rg -n "game.module\|choose_kept_module" crates apps` at bb42cb0e | One reader, `apps/desktop/src/project/feature.rs` |
| One install setting served every game | `rg -n "GameFolder" crates/qs-settings/src/lib.rs` at bb42cb0e | `game.folder` only |
| Export named QuakeWorld's game `original` | `GameNeeded` in `crates/qs-workbench/src/export.rs` at bb42cb0e, from `Flavour` | `Original` for Quake and QuakeWorld alike |
| Every way of playing goes through one function per surface | `rg -n "build_only\(" crates/qs-workbench/src` | Play (`built_program`), `project.test`, `scenario.run`, `vm.run` and export each choose a module; all now call `played_module` |
| A bare project can be written as a `quakec.toml` that opens as the same project | `a_bare_projects_games_make_its_project_file` (qc-project) | Same module names, kinds, sources, dialect and target |
| The open-project question would cover the window in tests that open projects directly | First run of the desktop suite with the question on every open | 95 of 361 failed; asked only on a user's open, 0 fail |

## Options

| Option | Consequences |
| --- | --- |
| A: keep guessing, add the CLI and MCP reading `game.module` | Smallest change; the game still changes with a build, a Hexen II project still needs `--game`, and nothing says a game is a guess |
| B: run configurations, as VS Code and JetBrains | Each configuration names a module, a game and an install; the most flexible, but a new file format and editor for a choice most projects make once, and the module's game still not in `quakec.toml` |
| C: state the game in `quakec.toml` per module, one install per title in the settings, one module played everywhere with `default_module` in the project | TrenchBroom's game, FTEQW's `GAME`, Cargo's `default-run`; New Project writes the game; opening a project whose game is guessed asks once and writes it; `project.info`, export and the toolbar name the game the same way |

## Decision

Option C. A module's game is its `[[module]] game`, else the project's `game`, else a guess from
its files or its built program (PRJ-3.15); a written game is never changed by a build. New
Project lists Original Quake, Quake rerelease (2021), QuakeWorld and Hexen II, each with the
install it plays from and a way to choose it, and every new project writes its `game`. When the
user opens a project whose modules' games are guessed, a dialog asks each one's game with the
guess chosen, and Save writes it into `quakec.toml` (`project.state_games`, PRJ-2.23); a bare
project gets a `quakec.toml` declaring its modules. Quake and Hexen II each keep an install
folder, `game.folder` and `game.hexen2_folder` (PRJ-3.14). The module played is the one named,
else the one chosen, kept in the project's settings and restored on open for every surface, else
`[project] default_module`, else the first server module that builds (PRJ-3.13). The editor
names games as Quake, Quake rerelease, QuakeWorld and Hexen II. Justin chose the four-game New
Project and the dialog on open over a note in the Project panel and the picker alone.

## Consequences

- `quakec.toml` gains `[[module]] game` and `[project] default_module` (PRJ-2.21, PRJ-2.22);
  PRJ-2.20, PRJ-3.9 and PRJ-3.12 are withdrawn for PRJ-2.24, PRJ-3.15 and PRJ-3.16.
- The settings gain `game.hexen2_folder`; `quakec-ide` takes `--game` as both titles' folder.
- `project.info` answers each module's `game` and `game_from`; `project.export` answers `game`
  as `quake`, `quake_rerelease`, `quakeworld` or `hexen2`; `project.test` and
  `quakec-ide test` take a module; `project.state_games` is new.
- qs-templates gains empty QuakeWorld and Hexen II projects; every starter writes its `game`.
- The question on open is asked only for a project the user opens in the app, so the agent and
  MCP clients are never stopped by it.
- Carried by L-182.

## Links

- L-182 and the pull request that merges this ADR.
- Related: ADR-0008 (game directories), ADR-0033 (one `qc_progs::Game`).
- TrenchBroom manual, "Game Configuration": https://trenchbroom.github.io/manual/latest/
- FTEQW manifest documentation, `GAME`: https://sourceforge.net/p/fteqw/code/HEAD/tree/trunk/specs/fte_manifests.txt
- Hammer's game configurations: https://developer.valvesoftware.com/wiki/Hammer_Configure_Options
- JetBrains run configurations: https://www.jetbrains.com/help/idea/run-debug-configuration.html
- Roblox Studio testing modes: https://create.roblox.com/docs/studio/testing-modes
- Cargo reference, `default-run`: https://doc.rust-lang.org/cargo/reference/manifest.html#the-default-run-field
- VS Code launch configurations: https://code.visualstudio.com/docs/debugtest/debugging-configuration
- Zed debugger configuration: https://zed.dev/docs/debugger
- Godot export presets: https://docs.godotengine.org/en/stable/tutorials/export/exporting_projects.html
