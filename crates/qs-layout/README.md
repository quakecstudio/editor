# qs-layout

How the app's window is arranged: which panels are open, how big they are, how the editor is split, and how the map
view is set up. It also has the default keys for every command.

It draws nothing. The window reads a `Layout` and shows it. The commands change it, so that you, a key and an agent
all arrange the window in the same way.

- **Layer:** L5 commands.
- **Spec sections:** none. The plan asks for it as requirements UI-2, UI-16 and UI-23.

The arrangement is kept in `layout.toml`, in the app's data folder. Undo passes over these commands, as it does in Zed
and VS Code: opening a panel is not an edit.

## Two kinds of command

- **Some change what is kept**, such as `view.toggle_panel`. The window sees the new `Layout` when it next draws.
- **Some ask the window to do something once**, such as `editor.go_to_line` or `view.focus_editor`. The `Layout` holds
  the request and counts the requests, so that the window does each one and none twice.

## Where things are

| Place | What is there |
| --- | --- |
| `lib.rs` | `Layout`, the panels, and where the keyboard goes |
| `docks.rs` | The three docks and the panels in them |
| `editor.rs` | Splitting the editor, wrapping lines, folding, and going to a line |
| `keys.rs` | The default keys |
| `map_view.rs`, `map_look.rs`, `map_camera.rs`, `map_grid.rs` | The map editor's views, moving its camera by keys, its camera settings and its grid |
| `zoom.rs` | Making everything bigger |
| `stage_manager.rs` | Whether macOS has Stage Manager on, which moves windows about |

## Adding a key

Every command must be in one of two lists in `keys.rs`: `DEFAULT_KEYS`, with its key, or `UNKEYED`, with the reason
that it has none. A test fails if a command is in neither, or if a key is used twice. Then run `cargo xtask keymap`
to write [`docs/keymap.md`](../../docs/keymap.md) again.
