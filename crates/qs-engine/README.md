# qs-engine

Starts the game from the IDE and talks to it. The game is our own program, `quakec-engine`, and it is the only one that
the IDE runs ([ADR-0005](../../docs/adr/0005-default-preview-target.md)).

The messages themselves are defined in [`qs-bridge`](../qs-bridge/README.md). This crate is the side that asks.

- **Layer:** L4 bridges.
- **Spec sections:** BRIDGE-1 to BRIDGE-4 of [`bridge-protocol.md`](../../docs/spec/bridge-protocol.md), and
  [`agent-play.md`](../../docs/spec/agent-play.md).

## Starting a game

1. **Make a folder to run in** (`run_root.rs`). An engine wants the game's files and the mod side by side. So
   `prepare_run_root` makes `build/run/` in the project, with a link to your Quake and a link to the built mod
   ([ADR-0008](../../docs/adr/0008-game-directories.md)). Nothing is written into your Quake folder.
2. **Find the program** (`launch.rs`). `locate_host` takes the one that you chose, or the one beside the app. It never
   downloads one.
3. **Start it.** `LaunchSpec::launch` runs it and waits until it answers.
4. **Talk to it** (`client.rs`). A `Client` has a method for each thing you can ask, such as `pause`, `screenshot`,
   `set_field` or `reload`.

What the game tells us without being asked is an **event**, such as a printed line or a stop at a breakpoint. The
client keeps the events in order. `take_events` gives them, and `wait_event` waits for one.

A game says at the start what it can do. A `Client` refuses anything else before it is sent.

## Tests

The tests here use a made-up game on a real connection. `cargo xtask bridge-client <game root>` talks to the real one.
