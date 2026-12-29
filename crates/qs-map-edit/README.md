# qs-map-edit

The map editor without its window: the map that is open, and every command that changes it. The app, the command line
and agents all edit maps with these commands.

It works on map files alone and never reads QuakeC. What it needs to know about the mod, it asks for.
TrenchBroom keeps the two apart in the same way.

- **Layer:** L5 commands. `layers.toml` forbids it to use any `qc-*` crate, `qs-workbench` or `qs-engine`.
- **Spec sections:** its tests cite [`map.md`](../../docs/spec/map.md), WAD-6 to WAD-8, BSP-19 and
  [`starts.md`](../../docs/spec/starts.md).

## Three words to know

- A **`MapDocument`** is the open map. It comes from a `.map`, or from a `.bsp`, of which only the entities can be
  edited. The file is kept byte for byte, so a saved map differs only where you changed it.
- The **`MapStore`** holds the document in a session.
- **`HasMap`** is the trait by which this crate asks for the rest: the project (`MapProject`), which knows the entity
  classes, and the running game (`LiveMap`), which can be shown an edit at once.
  [`qs-workbench`](../qs-workbench/README.md) answers both.

## An edit

Each command that changes the map goes through `edits.rs`. The change is made whole or not at all. Then the running
game is told, and one undo step is kept. The step holds only what changed.

## Where the commands are

| Commands | Place |
| --- | --- |
| Opening, saving, and entities: `map.open`, `map.set_key` | `lib.rs` |
| Flags, and pointing one entity at another | `flags.rs`, `links.rs` |
| Brushes: `map.brush_*` | `brushes.rs`, `brush_tools.rs`, `shapes.rs` |
| Textures, and how they lie on a face | `textures.rs`, `uv.rs`, `texture_import.rs` |
| Layers, groups, and copies that change together | `containers.rs`, `groups.rs` |
| Pieces kept to use again | `prefabs.rs` |
| The outline, the search and the list of problems | `outline.rs`, `query.rs` and `query/`, `issues.rs` |
| Making rooms and whole levels, with [`qs-map-gen`](../qs-map-gen/README.md) | `build.rs`, `generate.rs` |
| What an agent reads before it edits | `inspect.rs`, `survey.rs` |
| An agent's changes, waiting for you to accept | `review.rs` |
| Backups, and a file that another program changed | `backup.rs`, `disk.rs` |

[`docs/commands.md`](../../docs/commands.md) lists every command with its parameters.

## Adding a command

1. Write it in the file for its kind, with its parameters as a type.
2. Make the change through `edits.rs`, so that undo and the running game work.
3. Register it in `register_map_edit`. If it needs a game, use `register_map_game`.
4. Run `cargo xtask commands` to write the reference again.

## Tests

`testing.rs` has a map, a project and a game to test with. Other crates can use it with the `testing` feature.
