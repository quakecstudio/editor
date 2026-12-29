# qs-workbench

The project a person has open, and everything that can be done with it. It holds the open files, the
problems and the open map. It builds the project, starts the game on it and talks to that game while it
runs.

The window, the command line, the built-in agent and MCP all work through this crate. Each thing a
person can do is a command, such as `project.build` or `preview.play`. So all four do it the same way.
This crate draws nothing.

- **Layer:** L5 commands ([`docs/layers.md`](../../docs/layers.md)).
- **Shipped:** yes.
- **Every command and its parameters:** [`docs/commands.md`](../../docs/commands.md), which is generated.

What it leaves to other crates:

- `qs-commands` runs a command, checks what it needs and keeps the undo history.
- `qc-ide` reads the project's QuakeC and answers questions about it. `qc-codegen` compiles it.
- `qs-map-edit` edits the open map. The workbench holds the map and answers what the editor asks about
  the project's code and the running game.
- `qs-engine` starts the game's program and carries messages to and from it.
- `apps/desktop` draws the panels from what the workbench holds.

## Words to know

- **Workbench**: the open project and all that is known about it.
- **Module**: one program that a project builds, such as the server's `progs.dat` or the client's
  `csprogs.dat`.
- **Preview**: the game that Play starts, and what the IDE knows of it.
- **Host**: the program that runs the game, `quakec-engine`. It is a process of its own, unless the game
  is shown in the IDE's window.
- **Bridge**: the messages between the IDE and the host
  ([`bridge-protocol.md`](../../docs/spec/bridge-protocol.md)).
- **Mod folder**: `build/<mod>/` in the project. It holds what the game reads of the project: the
  program, the maps and the assets.
- **Run root**: the folder the host starts in. It joins the game's own files with the mod folder.
- **Staged edit**: a change to a file that waits for someone to accept it.
- **Open map**: the `.map` in the map view, with its unsaved edits.

## Where things are

All paths are under `src/`.

| Path | What it holds |
| --- | --- |
| `lib.rs` | `Workbench`: its fields, opening a project, and what the panels read each frame |
| `commands.rs` | `HasWorkbench`, which gives a command the workbench, and `register`, which lists the commands |
| `tree.rs`, `problem.rs`, `location.rs` | What the Project and Problems panels list, and a place as a line and a column |
| `open_files.rs`, `editing.rs` | The tabs and the file shown; changing, saving, reverting and formatting a file |
| `language.rs`, `next_edit.rs`, `search.rs` | Definition, references, completion, rename and quick fixes; suggested edits; search and replace |
| `check.rs` | The check that runs on its own thread as you type |
| `build.rs`, `build_options.rs`, `reported.rs` | Building and checking the project; what a compiler's options do around a build; a problem as a command answers it |
| `staged.rs`, `checkpoints.rs`, `git.rs` | Edits that wait for a decision, copies of the whole project, and git |
| `testing.rs`, `vm_run.rs` | The project's tests, and one function called alone |
| `precaches.rs`, `mod_files.rs`, `export.rs` | Files the game will not find, the files an engine's menus read, and the zip that players install |
| `models.rs`, `model_budget.rs`, `sprites.rs` | Reading and changing models and sprites |
| `games.rs`, `entity_classes.rs`, `tools.rs`, `reference.rs`, `sources.rs` | Facts about the project for a person or an agent: its games, its entities, its symbols, the language, and the values a parameter may take |
| `terminal.rs`, `open_paths.rs`, `files_changed.rs`, `recent.rs` | Shells and tasks, files handed over by the system, files changed by another program, and recent projects |
| `error.rs`, `ids.rs` | Why the workbench could not do what it was asked, and the numbers it names things by |
| `preview.rs`, `preview/` | The running game |
| `map.rs`, `map/` | The open map compiled, spawned and checked |

The running game, in `preview/`:

| Path | What it holds |
| --- | --- |
| `../preview.rs` | `Preview`: its state and its settings, and `HasPreview`, which gives a command the preview |
| `start.rs` | Play, from the build to the started host |
| `program.rs`, `run_files.rs`, `game_folders.rs` | The program that Play plays, the files it puts in the mod folder, and the game's own files |
| `controls.rs`, `selection.rs`, `debugging.rs` | Pause, step, restart, reload and stop; the picked entity; breakpoints and watches |
| `events.rs`, `entities.rs`, `debug.rs` | What the host tells, and what is kept of it: the entities, and where the game stopped |
| `map_changes.rs`, `full_swap.rs` | The open map's edits sent to the game, and the full compile put in the place of a fast one |
| `engine.rs` | What an agent uses to look at the game and play it |
| `game_options.rs`, `game_files.rs`, `dock.rs` | Single player, coop or deathmatch and its bots; whether a game folder is complete; where the game's window goes |
| `installed.rs`, `scenario.rs` | Playing an installed game with no project, and playing a scenario file |

The open map, in `map/`:

| Path | What it holds |
| --- | --- |
| `compile.rs`, `profile.rs`, `profile/` | Compiling the map, and lists of tasks that compile it and start the game |
| `play_from_here.rs`, `full_build.rs` | Playing from a point, and the full compile that runs behind it |
| `spawn.rs` | The map spawned with the project's program, with no window |
| `filter.rs`, `logic.rs`, `balance.rs`, `budget.rs`, `playable.rs` | Checks that read that spawned map: what a skill removes, what the triggers do, the monsters and items, the engine's limits, and whether the level can be finished |
| `check.rs`, `starts.rs`, `release.rs` | Checks that need no running game: keys and values, player starts, and what a released map needs |

## One Play, from the click to the running game

The Play button runs `preview.play`. The command is `PlayCommand` in `preview/start.rs`, which calls
`Preview::play`. These steps happen in this order.

1. **Build.** `Preview::checked_build` asks for `Workbench::built_program` (`preview/program.rs`). That
   compiles the module to play (`build.rs`) and puts its program in the mod folder. A project that does not
   compile stops here.
2. **Look for missing files.** `Workbench::missing_files` (`precaches.rs`) finds the models and sounds the
   code names that are in neither the project nor the game. They are only noted, since the game may never
   ask for them.
3. **Place the map**, when Play was given one. `place_project_map` (`preview/run_files.rs`) copies a map
   that the project compiled into the mod folder.
4. **Stop the game that runs now.** The program is checked first: one built for another game is refused.
5. **Place the assets.** `place_project_assets` copies the project's models, sounds and other files into
   the mod folder.
6. **Make the run root.** `game_base` (`preview/game_folders.rs`) finds the game's own files, and
   `qs_engine::prepare_run_root` joins them with the mod folder.
7. **Start the host.** `Preview::launch` starts `quakec-engine`, or the game inside the IDE's window. From
   here the preview is `Live` and has a connection to the host.
8. **Set the breakpoints and read the entities**, so that the panels have something to show.

Play returns once these are done. From then on `Preview::poll` (`preview/events.rs`) reads what the host has
sent: console lines, entities that came or went, a breakpoint reached. The window calls it on each frame, and
an agent through `preview.poll`.

When a step fails, `Preview::noted` puts the reason in the status and in the console. So the window shows it,
whoever asked for the Play.

**Play from here** (`map/play_from_here.rs`) differs in two ways. It first compiles the open map quickly.
When the game runs, it moves the player to the point given. A full compile then runs behind the game and
replaces the fast one when it is done. A map that leaks gets no full compile.

## Where to add things

| To add | Look at |
| --- | --- |
| A command | The file of the code it runs. Write the command beside that code, and register it in `commands.rs`, or in `preview/commands.rs` when it needs the game. Then run `cargo xtask commands` and `cargo xtask keymap` |
| A field of `Workbench` | The type that already holds that topic, such as `OpenFiles` or `MapWork`. A new field in `lib.rs` is for a new topic |
| Something the panels show | Work it out when a file changes, in `check.rs` and `editing.rs`. A frame only reads it |
| A step of Play | `preview/start.rs` |
| Something the host tells | `Preview::take_event` in `preview/events.rs`, and [`bridge-protocol.md`](../../docs/spec/bridge-protocol.md) first |
| A task of a compile profile | `Task` in `map/profile/task.rs` |
| A check of the open map | `map/spawn.rs` when it needs the spawned map, else `map/check.rs`. Its findings join `map.issues` |
| A step of the build | `build_module` in `build.rs` |

A test of one part is beside that part. `testing.rs` is not such a test: it is the code that runs a
project's own tests.

## Specifications

Most of this crate is ours to design, so it follows the plan and the tools it is modelled on. VS Code and Zed
are the model for the editor and the panels, and Roblox Studio for Play. These parts follow a written
specification:

| Part | Specification |
| --- | --- |
| The project file, tasks and the module played | [`project-file.md`](../../docs/spec/project-file.md) (PRJ) |
| Compiler options around a build | [`language.md`](../../docs/spec/language.md) (QC), [`dialect-fteqcc.md`](../../docs/spec/dialect-fteqcc.md) (FTEF) |
| The running game | [`bridge-protocol.md`](../../docs/spec/bridge-protocol.md) (BRIDGE), [`agent-play.md`](../../docs/spec/agent-play.md) (AGPLAY) |
| Scenarios and a project's tests | [`scenario.md`](../../docs/spec/scenario.md) (SCN), [`qc-tests.md`](../../docs/spec/qc-tests.md) (QCT) |
| The open map's checks | [`fire.md`](../../docs/spec/fire.md) (FIRE), [`balance.md`](../../docs/spec/balance.md) (BALANCE), [`budget.md`](../../docs/spec/budget.md) (BUDGET), [`starts.md`](../../docs/spec/starts.md) (START), [`map-release.md`](../../docs/spec/map-release.md) (RELEASE) |

`build_options.rs` is ported from id's `qcc` and from FTEQCC. Its header names the functions.
