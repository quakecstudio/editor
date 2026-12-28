# qs-game

The game that runs when you press Play. It loads a level from a Quake or Hexen II install, runs its
server, reads the keys, draws the picture and plays the sound. The `quakec-engine` program runs it in a
window of its own. The IDE runs the same code in its Game tab.

This crate puts the parts together. The parts are other crates: `qs-sim` is the server, which runs the
QuakeC and moves things. `qs-client` is the player's side, which reads what the server sends. `qs-render`
draws, `qs-sound` mixes the sound, and `qs-bots` plays the bots.

- **Layer:** L7 UI.

## Where things are

The code follows what happens when the game runs:

| Step | Place | What is there |
| --- | --- | --- |
| Start | `lib.rs`, `args.rs` | The command line, and which kind of run it asks for |
| Load a level | `load.rs`, `load/` | A file for each step: `files`, `server`, `client`, `sound`, `pictures`, `mesh`. Saved games are in `saves` |
| Play a frame | `played_level.rs` | The level being played, and what every kind of run does with it |
| Show it | `window.rs`, `headless.rs`, `view_script.rs` | What each kind of run does in its own way |

There are three kinds of run:

- **In a window**, for a person. The Game tab is this one too, drawn in a panel.
- **With no window** (`--headless`), for tests and for agents that play over the bridge.
- **A view script** (`--view-script`), which plays a list of steps and saves pictures and sound, to compare
  with id's engine.

`game.rs` holds the server of the level with its bots, and whether it is paused. The files in `game/`
answer the IDE: `commands` for most of what it asks, `debug` for breakpoints, `reload` for a new
`progs.dat`, `swap` for a changed map, and `agent` for an agent that plays.

## One frame, from a key to the picture

`Viewer::frame` in `window.rs` is the whole frame, one call to a line. A player who holds W goes through it
like this:

1. `read_keys` sees the key. W is bound to `+forward`, which goes to the console as if it were typed.
2. `serve_bridge` answers what the IDE asked since the last frame.
3. `client_commands` runs the commands that are the player's own. `+forward` holds the forward button.
4. `move_player` turns the held buttons and the mouse into a move, and sends it to the server.
5. `run_server` runs the server for one frame. The QuakeC runs here, and the player moves.
6. `act_on_host` does what the frame asked of the program: change level, save, load or quit. After a new
   level is loaded, the frame ends here.
7. `read_server` reads what the server sent: where things are now, sounds to start, text to print.
8. `draw` hands the scene to the renderer, with the status bar, the console or the menu over it.

A run with no window does the same in `Args::host_frame` in `headless.rs`, and draws only when it is asked
for a picture.

## Where to add things

| To add | Go to |
| --- | --- |
| A command line option | `args.rs` |
| A file that a level needs | The step in `load/` that uses it |
| Something every kind of run does in a frame | `played_level.rs`, called from `window.rs` and `headless.rs` |
| Something only the window does | A step of `Viewer::frame` in `window.rs` |
| A command that the IDE sends | `game/commands.rs`, after it is written in the bridge's specification |
| A setting of the player | `settings.rs` |

`seats.rs` and `window/seat.rs` are the other players on the same computer, each in a window of their own.
`demos.rs` records and plays demos.

What the program's options do is in [`apps/quakec-engine/README.md`](../../apps/quakec-engine/README.md).

**Spec:** [the bridge](../../docs/spec/bridge-protocol.md), [agents that play](../../docs/spec/agent-play.md),
[the client](../../docs/spec/engine/client.md), [input](../../docs/spec/engine/input.md),
[QuakeWorld](../../docs/spec/quakeworld.md) and [Hexen II](../../docs/spec/hexen2.md).
