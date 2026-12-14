# Agent play

Prefix: `AGPLAY` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how an agent plays the running game as a player does (AGT-11, L-199 to L-203): its
input goes through the player's own client and each game's own networking, frame by frame on a
stopped clock. It is this project's design, not engine behaviour. The prior art is the harnesses
that let models play games: Claude Plays Pokemon and Exo's Game Boy agent hold buttons for a
number of frames of a frozen game, ViZDoom's `make_action(buttons, tics)` in its synchronous
`PLAYER` mode runs the tics asked for and stops, and godot-mcp rides input inside a stepped
slice of a frozen clock. Implemented by `qs-game` (the host's `input` and `advance`), `qs-bridge`
(the commands, BRIDGE-2.12), `qs-engine` (the bridge client) and `qs-workbench` (`game.act`).

The buttons are id's, from `WinQuake/cl_input.c` at
id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d (`CL_InitInput`, INPUT-2.1), and
Hexen II's `+crouch` (H2-17.7) and inventory keys (H2-23.8).

## AGPLAY-1 Input and frames

**Source:** this design, over INPUT-2 (the client's buttons and the move they make), PHYS-9
(`SV_ClientThink`) and QW-14.9 (the QuakeWorld client's own frames).

The headless host runs its frames on the wall clock and the window on its own, so nothing an
agent asked for landed on a frame it chose. `input` and `advance` make the agent a player with
its hands on the keys and the clock in its control.

### Behaviour

- **AGPLAY-1.1** `input` and `advance` are bridge commands, each flagged by a capability
  (BRIDGE-2.12). While a frame is stopped at a statement each is answered with `-32008` (stopped
  in frame), as the other commands that change the world are (BRIDGE-4.6).
- **AGPLAY-1.2** `input` with `buttons` holds those buttons from then on and lets go every other:
  `forward`, `back`, `moveleft`, `moveright`, `moveup`, `movedown`, `jump`, `attack`, `use` and
  `speed`, and under Hexen II `crouch`. Each button newly held runs its `+` command and each let
  go its `-` command through the console, as a key bound to it runs its line, so the client's
  buttons make the move (INPUT-2.1, INPUT-2.2); a button held still runs nothing, so it stays
  held without being pressed again. The commands reach the client before the next move is made,
  in the window and headless, so a button held before an `advance` is in its first frame's move,
  at 0.5 of its speed in the frame it is pressed (INPUT-2.2). With no `buttons` the buttons stay
  as they are. A button the game has not, `crouch` outside Hexen II, is answered with `-32602`
  (invalid params) and nothing runs. The buttons stay held on the next level, as a key held
  down does.
- **AGPLAY-1.3** `input` with `turn` turns the player's view before the next move: `by` adds a
  pitch and a yaw in degrees to where the view looks, `to` sets them. The move then clamps the
  pitch as `CL_AdjustAngles` does (INPUT-2.3), and the server reads the view's angles from the
  move, as it reads a player's. While the window flies its free camera the player makes no move,
  so a turn asked for then is dropped rather than made when the camera lands.
- **AGPLAY-1.4** `input` with `impulse` runs `impulse <n>`; under Hexen II `inventory` runs
  `invleft`, `invright` or `invuse` for `left`, `right` or `use` (H2-23.8), and outside Hexen II
  it is answered with `-32602` and nothing runs. The answer is the server's time.
- **AGPLAY-1.5** `advance` with `frames`, a whole number from 1 to `AGPLAY_MOST_FRAMES`, pauses a
  running game first, with `state/changed` to `paused` and reason `pause` (BRIDGE-3.3), then runs
  that many whole host frames on the stopped clock: each makes the player's move from the
  buttons held, runs a server frame and has the player's client read what its server sent, the
  QuakeWorld client's own exchange of packets with its server included (QW-14.9). Each is 1/72
  of a second whatever the wall clock says: headless the frames run as fast as they can, the
  window runs one each time it draws, and a game in the IDE's own Game tab, whose thread waits
  for the answer and draws nothing meanwhile, runs one each time the waiting client lets it
  answer, drawn nowhere. While a demo plays each frame counted is the demo's, the server
  standing still (CLIENT-10.6). It is answered once they have run, and the game stays paused
  until `resume`. An `advance` while one runs, with no level running (PHYS-13.14), or while a
  stop in a spawn function holds the level's load (WORLD-9.7) is answered with `-32602` and
  nothing runs. A level change under an `advance` goes on counting its frames on the next level;
  one whose load a stop in a spawn function holds ends it, answered with `end` `breakpoint`, as
  only a `step` or `resume` lets the load go on.
- **AGPLAY-1.6** The answer of `advance` is `frames`, the host frames that ran, `end`, and the
  server's `time`. `end` is `done` once every frame asked for ran, `error` when a frame stopped
  with a run error, which pauses the game (BRIDGE-3.3), `breakpoint` when a frame stopped at a
  breakpoint (WORLD-9.6), and `no_level` when the server stopped under it; the frame that ended
  it is counted.
- **AGPLAY-1.7** A button held moves the player as a player's key does: in Quake and Hexen II
  the move goes to the server each host frame and `SV_ClientThink` and the walk carry it
  (PHYS-9.1 to PHYS-9.4); in QuakeWorld it goes only in the client's own packets, each carrying
  the milliseconds since the last (`CL_SendCmd`'s `cmd->msec`), and the server moves the player
  by them as pmove does, so the QuakeWorld client's rate and prediction apply as they do to a
  player.
- **AGPLAY-1.8** The same `input` and `advance` calls from the same start give the same frames:
  the same origins, frame for frame, in each game (SCN-2.5).
- **AGPLAY-1.9** `game.act` is a command of the registry, for the CLI and MCP: it takes the
  `buttons` held, a `turn`, an `impulse`, Hexen II's `inventory` and the `frames` to run,
  1 when absent, sends `input` then `advance`, and answers `advance`'s answer. With no game
  running it is refused as every game command is (its precondition), and a game it paused stays
  paused between calls. `frames` outside 1 to `AGPLAY_MOST_FRAMES` is refused before anything is
  sent, so a refused call leaves the buttons as they were.
- **AGPLAY-1.10** The `field/set` and `entity/edit` edits held while the game is paused
  (BRIDGE-4.4) apply when an `advance` starts, before its first frame, as `resume` applies them,
  so the frames play with them and the game stays paused.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_MOST_FRAMES` | 720 | this design: ten seconds of 1/72, inside the bridge client's 30 seconds a request waits with the window drawing one frame at 60 a second (12 seconds) |
