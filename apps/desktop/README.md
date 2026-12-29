# quakec-studio

The desktop app: the window a person works in. It draws the project's files, the code editor, the map
editor, the running game and the agent's panel, and it turns clicks and keys into commands.

The app decides very little itself. Each thing a person can do is a command, such as `file.save` or
`map.move_entity`, which a lower crate carries out. The command line, the built-in agent and MCP run the same
commands. So a click and an agent do the same thing in the same way, and both can be undone.

- **Layer:** apps ([`docs/layers.md`](../../docs/layers.md)).
- **Shipped:** yes.
- **Spec sections:** none. It implements plan requirements, not engine behaviour.
- **Requirements:** UI-2, UI-14, UI-15 and CONV-16.
- **Every command and every key:** [`docs/commands.md`](../../docs/commands.md) and
  [`docs/keymap.md`](../../docs/keymap.md), which are generated.
- **Run it:** `cargo run -p quakec-studio -- <project folder>`.

What it leaves to other crates:

- `qs-workbench` holds the open project, its files and problems, and talks to the running game.
- `qs-layout` holds which panels are shown and how large, and lists the default keys.
- `qs-commands` runs a command, checks what it needs and keeps the undo history.
- `qs-map-edit` edits the open map. This crate draws it and says what to edit.
- `qs-editor-view` is the text view of the code editor, and `qs-render` draws compiled maps.
- `qs-game` is the game that runs in the Game tab.
- `qs-agent` runs the built-in agent, and `qs-acp` talks to external ones.

## Words to know

- **egui**: the library that draws the window. It keeps no widgets between frames. Each frame the code
  draws every part again, and each part says at once whether it was clicked.
- **Frame**: one drawing of the window. A frame runs when there is input, or when something asked for one.
- **Shell**: the window's state (`shell.rs`), and the code that draws a frame of it.
- **Session**: the commands, and what they work on: the layout, the workbench and the running game.
- **Feature**: a part of the window with its own state, such as the agent or the map (`features.rs`).
- **Action**: what a panel asks for, such as `MapAction::Save`. A panel returns its actions and changes
  nothing itself.
- **Dock**: the left, right or bottom side of the window, which shows one of its panels at a time.
- **Centre**: the space between the docks. Its tabs are the open files, Search, Game and Map.
- **Pane**: one view of the map: in 3D, or from the top, the front or the side.

## Where things are

All paths are under `src/`.

| Path | What it holds |
| --- | --- |
| `main.rs`, `launch.rs`, `open_documents.rs` | Starting the app, giving a second launch's files to the window already open, and files opened from Finder |
| `lib.rs` | `App`: the window's state with the menu bar and the system's display settings |
| `shell.rs`, `shell/` | `Shell`, and each part of the window |
| `features.rs` | The features, and which panel each draws |
| `map.rs`, `map/` | The map editor |
| `agent.rs`, `agent/` | The agent's panel |
| `editor.rs`, `editors.rs`, `code_style.rs` | The code editor, the editors of the tabs and the second pane, and the colours of the code |
| `multibuffer.rs`, `picker.rs`, `finder.rs` | The Search tab, going to a symbol or a tab, and finding a file by name |
| `project.rs`, `project/feature.rs` | The Project, Symbols and Problems panels, and opening and making a project |
| `welcome.rs`, `new_project.rs`, `game_question.rs`, `game_guide.rs` | The Welcome page, the New Project dialog, which game a project is for, and how to get the game's files |
| `entities.rs`, `debugger.rs`, `game_view.rs` | The running game: its entities and their fields, the debugger, and the game drawn in its tab |
| `play_options.rs`, `play_installed.rs` | The choices beside Play, and playing an installed game with no project |
| `git_panel.rs`, `terminal.rs` | The Git and Terminal tabs |
| `palette.rs`, `command_line.rs`, `pick.rs`, `suggest.rs` | The command palette, the command line, what a click in the map answers it, and a field that offers values as you type |
| `keymap.rs`, `menu.rs` | Which key runs which command, and the menus |
| `strings.rs`, `help.rs`, `icons.rs`, `theme.rs`, `display.rs`, `fallback.rs`, `markdown.rs` | Every word the window shows, the help buttons, icons, colours, the system's light, dark and contrast settings, fonts for rare characters, and formatted text |
| `disk_watch.rs`, `update.rs`, `about.rs` | Files changed by another program, the notice of a later release, and the About window |
| `bench.rs` | The project that the editor's speed is measured on |

The parts of the window, in `shell/`:

| Path | What it holds |
| --- | --- |
| `../shell.rs` | `Shell`: its fields, its settings, and one frame as a list of steps |
| `workspace.rs`, `requests.rs`, `error.rs` | What the commands work on, how an action is carried out, and why a command did not run |
| `area.rs`, `headings.rs` | The names of the window's parts, and the headings every panel is made of |
| `toolbar.rs`, `docks.rs`, `centre.rs`, `status_bar.rs` | The toolbar, the panels at the sides and their sizes, the tabs of the centre, and the status bar |
| `editor_tab.rs`, `map_tab.rs`, `game.rs` | What each tab of the centre shows |
| `editor_requests.rs`, `navigation.rs`, `keys.rs` | What the code editor asks for, going to a file and a line, and the keys |
| `play.rs`, `project.rs`, `agent.rs` | Play, opening a project, and starting the agent |

The map editor, in `map/`:

| Path | What it holds |
| --- | --- |
| `editor.rs`, `editor/` | `MapEditor`: its state, one frame of a pane (`pane.rs`), the cameras, the keys, the menu and the Properties panel |
| `feature.rs`, `feature/` | The commands that the map editor's actions run, and what is read again when the map changes |
| `tools.rs`, `tools/` | The brush tools: which there are, what the mouse does with each, and what a drag ends in |
| `scene.rs`, `shading.rs`, `panes.rs`, `view.rs` | What there is to draw and to pick, its textures and light, how a pane sees the map, and a compiled map drawn by `qs-render` |
| `select.rs`, `groups.rs`, `outline.rs`, `fields.rs`, `uv.rs` | Selecting, hiding and layers, the list of all entities, the fields of the keys, and the textures of single faces |
| `browser.rs`, `prefabs.rs`, `texture_browser.rs`, `texture_import.rs` | The tabs below the view that things are dragged from, and importing a picture as a texture |
| `issues.rs`, `leaks.rs`, `logic.rs`, `balance.rs`, `budget.rs`, `playable.rs` | What the checks of the map found |
| `profiles.rs`, `review.rs` | Compiling with a profile, and the agent's edits that wait for a decision |

The agent's panel, in `agent/`:

| Path | What it holds |
| --- | --- |
| `../agent.rs` | `AgentPanel`: its threads, and starting one |
| `thread.rs`, `external.rs` | A task of the built-in agent, and a task of an external one such as Claude Code |
| `panel.rs`, `thread_view.rs`, `past_threads.rs`, `setup.rs` | Drawing the panel, one thread, the threads kept, and the form for the model provider |
| `feature.rs` | The commands that the panel's actions run |

## One frame, from the input to the picture

egui calls `App::ui`. On macOS that first carries out the menu items chosen since the last frame. Then
`Shell::ui` draws the frame, in this order.

1. **Take in what happened outside.** `follow_agent` takes what the agents' models have sent.
   `answer_host` runs the commands that MCP sent. `follow_opened_paths` opens files handed over by the
   system. `follow_game` reads what the running game told.
2. **Take the check's results.** The project is checked on another thread as you type. The Problems panel
   shows what that check found.
3. **Read the keys** (`shell/keys.rs`). A key that is bound to a command runs it. The code editor, the map
   view and the game keep their own keys while they have the keyboard.
4. **Draw the toolbar, the dialogs, the status bar and the command line.** Each says what was clicked, and
   the shell does it.
5. **Draw the panels at the sides** (`Shell::panel` in `shell/docks.rs`). `Features::region_ui` asks the
   shown feature to draw its panel. The panel returns actions, which `Shell::apply` carries out once the
   panel is drawn.
6. **Draw the centre** (`shell/centre.rs`) in the space that is left: the tabs, and then the tab shown.
7. **Draw what lies over the window**: the palette, the file finder and the pickers.
8. **Write the layout to its file** when it changed and no mouse button is held.

A panel never changes the project while it draws. It returns an action, and the action runs a command.

**An example: moving an entity in the map.** You press the right arrow with an entity selected.

1. `MapEditor::pane` (`map/editor/pane.rs`) sees that the pane has the keyboard, reads the key and returns
   `MapAction::Move`.
2. `Shell::map_tab` gives the action to `MapFeature::map_actions` (`map/feature/edits.rs`), which runs
   `map.move_entity`.
3. `qs-map-edit` moves the entity in the open map and remembers how to undo it.
4. On the next frame the map's revision has changed. So the scene is built again and drawn with the entity
   in its new place.

## Where to add things

| To add | Look at |
| --- | --- |
| Something a person can do | A command first, in the crate that owns what it changes. Then the control or the key that runs it |
| A panel | `DockPanel` in `qs-layout`, and `region_ui` in `features.rs` |
| A key | `qs-layout`'s default keys, then `cargo xtask keymap`. The map view's own keys are read in `map/editor/shortcuts.rs` |
| A menu item | The table in `menu.rs` |
| An edit in the map editor | An action in `map/editor/actions.rs`, and its command in `map/feature/edits.rs`. A brush edit goes in `map/tools/action.rs` and `map/feature/brushes.rs` |
| A brush tool | `MapTool` in `map/tools/tool.rs`. The compiler then names each place that must know it |
| A word the window shows | `strings.rs`. A test fails on a text written in the files that draw |
| A field of `Shell`, `MapEditor` or `AgentPanel` | The type that already holds that topic. A new field beside the others is for a new topic |
| A file the window reads each frame | Read it when it changes, not on the frame |

## Tests and pictures

A test of one part is beside that part. A test of the whole window is in `tests/`, a file for each topic,
and `tests.rs` holds what they share. They run the app with no window open and find a control by its name,
as a screen reader does. So a control with no name fails a test.

`snapshots.rs` draws the app in a window of 1440 by 900 and compares it with the pictures in `snapshots/`.
A difference leaves `<name>.new.png` and `<name>.diff.png` beside the picture.

- `make snapshots` writes the pictures again.
- `make screenshots` writes the same pictures to `docs/screenshots/`.
- The pictures are made on macOS. Linux and Windows may differ in a few pixels.

`smoke.rs` is the part of `cargo xtask smoke` that uses the window. `fixtures/` holds the small projects
that the tests open.

`examples/problems_corpus.rs` opens a real codebase and clicks every problem. CI runs it:

```text
cargo run -p quakec-studio --example problems_corpus -- <rerelease codebase>
```

## Looks, fonts and a screen reader

- **Colours and sizes** come from `docs/design/tokens.toml`. `cargo xtask contrast` holds both themes to
  WCAG AA.
- **Fonts** are in `assets/fonts/`: IBM Plex Sans, JetBrains Mono, Lucide's icons, and Noto Sans SC for
  Chinese and Japanese. Each has its license beside it and a row in `ATTRIBUTION.md`. A character that none
  of them has is drawn in a font of the system (`fallback.rs`).
- **Names for a screen reader**: every area and control has one. A focus command, such as Cmd+2, gives a
  panel the keyboard, and Tab then walks through it.
- **The mockups** that the window follows are in [`docs/design/`](../../docs/design/README.md).

## Where the behaviour comes from

The app follows established tools, so that a person finds what they know:

| Part | Modelled on |
| --- | --- |
| The code editor, its keys, the palette, search and the agent's panel | Zed, and VS Code for some keys |
| The map editor and its keys | TrenchBroom ([`docs/map-editor.md`](../../docs/map-editor.md)) |
| The command line | AutoCAD's command window |

The user's own settings and keys are described in [`docs/settings.md`](../../docs/settings.md) and
[`docs/keymap.md`](../../docs/keymap.md). What the app sends over the network is in
[`docs/privacy.md`](../../docs/privacy.md).
