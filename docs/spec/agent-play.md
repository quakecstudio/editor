# Agent play

Prefix: `AGPLAY` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how an agent plays the running game as a player does (AGT-11, L-199 to L-203): its
input goes through the player's own client and each game's own networking, frame by frame on a
stopped clock. It is this project's design, not engine behaviour. The prior art is the harnesses
that let models play games: Claude Plays Pokemon and Exo's Game Boy agent hold buttons for a
number of frames of a frozen game, ViZDoom's `make_action(buttons, tics)` in its synchronous
`PLAYER` mode runs the tics asked for and stops, and godot-mcp rides input inside a stepped
slice of a frozen clock. Implemented by `qs-game` (the host's `input`, `advance` and `state`),
`qs-client` (what the status bar shows and the entities the client was sent), `qs-bridge` (the
commands, BRIDGE-2.14), `qs-engine` (the bridge client) and `qs-workbench` (`game.act` and
`game.state`).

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
  (BRIDGE-2.14). While a frame is stopped at a statement each is answered with `-32008` (stopped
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

## AGPLAY-2 The state digest

**Source:** this design, over HUD-1 (Quake's status bar), QW-16 (QuakeWorld's), H2-23 (Hexen
II's), CLIENT-1.4 (`cl.intermission`), H2-18.9 (Hexen II's intermission screens) and
QW-14 (the QuakeWorld client's frames of packet entities).

An agent that plays needs to read what a player sees: the level, whether it plays, its numbers
and what is near it. The digest reads them from the player's own client, as it drew them, and
from the server what the client does not hold, so an agent's reading agrees with the screen.

### Behaviour

- **AGPLAY-2.1** `state` is a bridge command, flagged by a capability (BRIDGE-2.14), that takes
  an optional `radius`, a number above 0, `AGPLAY_RADIUS` when absent, and answers with the
  digest; any other `radius` is answered with `-32602` (invalid params). It is answered once the
  player's client has read the frame's messages, in the window and headless alike, and the answer
  is sent when the host next serves the bridge, so the digest is the frame the screen shows.
- **AGPLAY-2.2** The answer of `advance` (AGPLAY-1.6) also holds the digest after its last
  frame, as `state`, read the same way, with `AGPLAY_RADIUS`. When the progs do not read, as
  after a `reload` left ones that do not, the digest cannot be read: the `advance` is answered
  without it, so the frames it ran and its end are not lost, and a `state` is answered with
  `-32603` (internal error).
- **AGPLAY-2.3** The digest's `level` is the map the server runs, the level's title as the
  client read it (`cl.levelname`) and the server's time, and its `player` is: `intermission`
  while the client shows a level's end, `cl.intermission` 1 (`svc_intermission`), and under
  Hexen II any intermission screen but its finales; `finale` while it shows the game's end,
  `cl.intermission` 2 (`svc_finale`) or 3 (`svc_cutscene`), and under Hexen II, which has no
  `svc_finale` (H2-18.1), the screens 6 to 8 (`CL_SetupIntermission`'s "`6 + 386 to 8 + 386 for
  the finale`"), 9 (the bundle's finale) and 10 (the mission pack's end); else `dead` when the
  health the status bar shows is 0 or less and `alive` when it is above. While the player's
  client has not signed on to the level the server runs, or the server has not spawned the
  player there (`host_client->spawned`; a QuakeWorld client hears of a new level only from its
  next packet), as on a new level until its signon ends, the digest is its `level` and `player` `loading`, and nothing more. With no level
  running the digest is `level` null and `player` `no_level`, and nothing more.
- **AGPLAY-2.4** The digest's `bar` is what the player's status bar shows, read as it reads
  them: in Quake, the rerelease, each mission pack and QuakeWorld the health, the armour (666
  under the pentagram, as it draws), the ammunition number, the active weapon by the name of
  the picture the bar marks it with (`axe` for the axe, which has none: `IT_AXE`, and under
  Rogue `RIT_AXE`, 2048, since Rogue's lava nailgun, `RIT_LAVA_NAILGUN`, has `IT_AXE`'s bit,
  4096, in WinQuake/quakedef.h; Hipnotic's and Rogue's own weapons by theirs), the shells, nails, rockets and cells, and the items it draws by their
  pictures' names; in Hexen II the class, the health (-99 at the least, as it draws), the armour
  class `CalcAC` reckons for the class, the blue and green mana (at most the maximum, as it
  draws), the level and each artifact carried with its count.
- **AGPLAY-2.5** The digest's `origin`, `velocity` and `water_level` are the player's edict's
  on the server (edict 1, the first client's), `on_ground` whether its `flags` hold
  `FL_ONGROUND`, and `angles` the client's view angles.
- **AGPLAY-2.6** The digest's `entities` are those the player's client was sent in the last
  message it read with a model, the world and the player left out: in Quake and Hexen II each
  entity the message updated, and in QuakeWorld the players and packet entities of the last
  packet; each within the radius of the player's origin, nearest first, with its number
  (`edict`), the server's `classname` and `health` when the edict is in use and has them, the
  client's `origin`, its model's name and its `distance`.
- **AGPLAY-2.7** `game.state` is a command of the registry, for the CLI and MCP: it takes the
  optional `radius`, sends `state` and answers the digest; with no game running it is refused as
  every game command is (its precondition). `game.act`'s answer holds the digest as `advance`'s
  does.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_RADIUS` | 1024 | this design: the rooms around the player, so the list stays short; `radius` asks for more or less |
