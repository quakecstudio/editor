# Agent play

Prefix: `AGPLAY` (registered in [`README.md`](README.md)). IDs follow the rules there:
never renumbered, never reused, withdrawn rather than deleted.

Describes how an agent plays the running game as a player does (AGT-11, L-199 to L-203): its input
goes through the player's own client and each game's own networking, frame by frame on a stopped
clock. It is this project's design, not engine behaviour. The prior art is the harnesses that let
models play games:

- Claude Plays Pokemon and Exo's Game Boy agent hold buttons for a number of frames of a frozen
  game.
- ViZDoom's `make_action(buttons, tics)` in its synchronous `PLAYER` mode runs the tics asked for
  and stops.
- godot-mcp rides input inside a stepped slice of a frozen clock. Its `step_until` steps until a
  condition holds.
- Exo's `save_checkpoint` and `load_checkpoint` rewind.

Implemented by:

- `qs-game`: the host's `input`, `advance`, `state`, `checkpoint`, `restore`, `goto` and the view.
- `qs-client`: what the status bar shows, the entities the client was sent and the damage it read.
- `qs-sim`: the world's fields.
- `qs-bridge`: the commands, BRIDGE-2.24, and the conditions.
- `qs-engine`: the bridge client.
- `qs-workbench`: `game.act`, `game.state`, `game.checkpoint` and `game.restore`.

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
  (BRIDGE-2.18). While a frame is stopped at a statement each is answered with `-32008` (stopped
  in frame), as the other commands that change the world are (BRIDGE-4.6).
- **AGPLAY-1.2** `input` with `buttons` holds those buttons from then on and lets go every other:
  `forward`, `back`, `moveleft`, `moveright`, `moveup`, `movedown`, `jump`, `attack`, `use` and
  `speed`, and under Hexen II `crouch`. Each button newly held runs its `+` command and each let go
  its `-` command through the console, as a key bound to it runs its line. So the client's buttons
  make the move (INPUT-2.1, INPUT-2.2). A button held still runs nothing, so it stays held without
  being pressed again. The commands reach the client before the next move is made, in the window and
  headless. So a button held before an `advance` is in its first frame's move, at 0.5 of its speed
  in the frame it is pressed (INPUT-2.2). With no `buttons` the buttons stay as they are. A button
  the game has not, `crouch` outside Hexen II, is answered with `-32602` (invalid params) and
  nothing runs. The buttons stay held on the next level, as a key held down does.
- **AGPLAY-1.3** `input` with `turn` turns the player's view before the next move: `by` adds a
  pitch and a yaw in degrees to where the view looks, `to` sets them. The move then clamps the
  pitch as `CL_AdjustAngles` does (INPUT-2.3), and the server reads the view's angles from the
  move, as it reads a player's. While the window flies its free camera the player makes no move,
  so a turn asked for then is dropped rather than made when the camera lands.
- **AGPLAY-1.4** `input` with `impulse` runs `impulse <n>`; under Hexen II `inventory` runs
  `invleft`, `invright` or `invuse` for `left`, `right` or `use` (H2-23.8), and outside Hexen II
  it is answered with `-32602` and nothing runs. The answer is the server's time.
- **AGPLAY-1.5** `advance` takes `frames`, a whole number from 1 to `AGPLAY_MOST_FRAMES`. It pauses
  a running game first, with `state/changed` to `paused` and reason `pause` (BRIDGE-3.3). It then
  runs that many whole host frames on the stopped clock. Each frame makes the player's move from the
  buttons held, runs a server frame, and has the player's client read what its server sent. The
  QuakeWorld client's own exchange of packets with its server is included (QW-14.9). Each is 1/72 of
  a second whatever the wall clock says:
  - Headless, the frames run as fast as they can.
  - The window runs one each time it draws.
  - A game in the IDE's own Game tab, whose thread waits for the answer and draws nothing meanwhile,
    runs one each time the waiting client lets it answer, drawn nowhere.

  While a demo plays each frame counted is the demo's, the server standing still (CLIENT-10.6). It
  is answered once they have run, and the game stays paused until `resume`. An `advance` while one
  runs, with no level running (PHYS-13.14), or while a stop in a spawn function holds the level's
  load (WORLD-9.7) is answered with `-32602` and nothing runs. A level change under an `advance`
  goes on counting its frames on the next level. A load that a stop in a spawn function holds ends
  the `advance`, answered with `end` `breakpoint`, as only a `step` or `resume` lets the load go on.
- **AGPLAY-1.6** The answer of `advance` is `frames`, the host frames that ran, `end`, and the
  server's `time`. `end` is one of these, and the frame that ended it is counted:
  - `done` once every frame asked for ran.
  - `error` when a frame stopped with a run error, which pauses the game (BRIDGE-3.3).
  - `breakpoint` when a frame stopped at a breakpoint (WORLD-9.6).
  - `no_level` when the server stopped under it.
- **AGPLAY-1.7** A button held moves the player as a player's key does:
  - In Quake and Hexen II the move goes to the server each host frame, and `SV_ClientThink` and the
    walk carry it (PHYS-9.1 to PHYS-9.4).
  - In QuakeWorld it goes only in the client's own packets, each carrying the milliseconds since the
    last (`CL_SendCmd`'s `cmd->msec`). The server moves the player by them as pmove does. So the
    QuakeWorld client's rate and prediction apply as they do to a player.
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
- **AGPLAY-1.11** A game in the IDE's own Game tab has a thread that waits for an answer and draws
  nothing meanwhile. It runs a frame drawn nowhere each time the waiting client lets it answer while
  a request's answer is pending on a frame. Such a request is:
  - an `advance` running (AGPLAY-1.5);
  - a `state`, `checkpoint` or `restore` answered once the client has read a frame (AGPLAY-2.1,
    AGPLAY-3.7);
  - a `goto` waiting for the bots' graph (AGPLAY-4.31).

  A paused game's frame runs no server frame, so the clock stays stopped; without it, those answers
  would wait for a frame the waiting thread never draws.
- **AGPLAY-1.12** A `turn` stops the view's pitch drift (VIEW-2.1) as it turns the view, as a
  look key does: id's `CL_AdjustAngles` (`cl_input.c`) calls `V_StopPitchDrift ();` once
  `lookup` or `lookdown` moved the pitch, and `V_StopPitchDrift` (`view.c`) sets
  `cl.nodrift = true;`. Without it a player on the ground whose freelook is off has its pitch
  drift back toward `idealpitch` (VIEW-2.2) after the turn, and a shot aimed up lands low. The
  drift starts again as it would after a look key: after the player has walked forward at
  `cl_forwardspeed` for `v_centermove` seconds.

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

- **AGPLAY-2.1** `state` is a bridge command, flagged by a capability (BRIDGE-2.18), that takes
  an optional `radius`, a number above 0, `AGPLAY_RADIUS` when absent, and answers with the
  digest; any other `radius` is answered with `-32602` (invalid params). It is answered once the
  player's client has read the frame's messages, in the window and headless alike, and the answer
  is sent when the host next serves the bridge, so the digest is the frame the screen shows.
- **AGPLAY-2.2** The answer of `advance` (AGPLAY-1.6) also holds the digest after its last frame, as
  `state`, read the same way, with `AGPLAY_RADIUS`. When the progs do not read, as after a `reload`
  left ones that do not, the digest cannot be read. The `advance` is then answered without it, so
  the frames it ran and its end are not lost. A `state` is answered with `-32603` (internal error).
- **AGPLAY-2.3** The digest's `level` is the map the server runs, the level's title as the client
  read it (`cl.levelname`) and the server's time, and its `player` is:
  - `intermission` while the client shows a level's end, `cl.intermission` 1 (`svc_intermission`),
    and under Hexen II any intermission screen but its finales.
  - `finale` while it shows the game's end, `cl.intermission` 2 (`svc_finale`) or 3
    (`svc_cutscene`). Hexen II has no `svc_finale` (H2-18.1). Under it the finales are the screens 6
    to 8 (`CL_SetupIntermission`'s "`6 + 386 to 8 + 386 for the finale`"), 9 (the bundle's finale)
    and 10 (the mission pack's end).
  - Otherwise `dead` when the health the status bar shows is 0 or less, and `alive` when it is
    above.

  On a new level until its signon ends, the digest is its `level` and `player` `loading`, and
  nothing more. That is while the player's client has not signed on to the level the server runs, or
  the server has not spawned the player there (`host_client->spawned`). A QuakeWorld client hears of
  a new level only from its next packet. With no level running the digest is `level` null and
  `player` `no_level`, and nothing more.
- **AGPLAY-2.4** The digest's `bar` is what the player's status bar shows, read as it reads them. In
  Quake, the rerelease, each mission pack and QuakeWorld it has:

  - The health, the armour (666 under the pentagram, as it draws) and the ammunition number.
  - The active weapon, by the name of the picture the bar marks it with. The axe has none, so it is
    `axe`: `IT_AXE`, and under Rogue `RIT_AXE`, 2048, since Rogue's lava nailgun,
    `RIT_LAVA_NAILGUN`, has `IT_AXE`'s bit, 4096, in WinQuake/quakedef.h. Hipnotic's and Rogue's own
    weapons go by their pictures.
  - `weapons`, the player's own weapons its inventory row draws (HUD-1.4, HUD-4.2), by the same
    names. The axe is not among them, as it has no picture. Under Rogue the powered-up weapon is
    there only while it is the active one (HUD-5.1).
  - The shells, nails, rockets and cells.
  - The items it draws, by their pictures' names.

  In Hexen II it has:

  - The class, the health (-99 at the least, as it draws) and the level.
  - The armour class `CalcAC` reckons for the class.
  - The blue and green mana (at most the maximum, as it draws).
  - Each artifact carried with its count.
  - `pieces`, the puzzle pieces held. A piece has its full name in `puzzles.txt` (H2-23.7). One that
    file does not list has its short name.
- **AGPLAY-2.5** The digest's `origin`, `velocity` and `water_level` are the player's edict's
  on the server (edict 1, the first client's), `on_ground` whether its `flags` hold
  `FL_ONGROUND`, and `angles` the client's view angles.
- **AGPLAY-2.6** The digest's `entities` are those the player's client was sent in the last message
  it read with a model, the world and the player left out. In Quake and Hexen II they are each
  entity the message updated, and in QuakeWorld the players and packet entities of the last packet.
  Each is within the radius of the player's origin, nearest first. Each has:
  - its number (`edict`);
  - the server's `classname` and `health` when the edict is in use and has them;
  - the client's `origin`;
  - its model's name and its `distance`.
- **AGPLAY-2.7** `game.state` is a command of the registry, for the CLI and MCP: it takes the
  optional `radius`, sends `state` and answers the digest; with no game running it is refused as
  every game command is (its precondition). `game.act`'s answer holds the digest as `advance`'s
  does.
- **AGPLAY-2.8** The digest's `liquid` is the liquid the player's feet are in, by its edict's
  `watertype` (PHYS-8.4). It is `water` for `CONTENTS_WATER` (-3), `slime` for `CONTENTS_SLIME`
  (-4), `lava` for `CONTENTS_LAVA` (-5), and `null` for any other, as out of a liquid. So an agent
  knows the damage it takes there is the liquid's (BOT-2.4), as a player sees the screen tinted.
- **AGPLAY-2.9** Of the entities of AGPLAY-2.6, the digest lists only those the player could see by
  looking round. A line from the player's eye (its `origin` plus `view_ofs`) must reach the edict:
  it meets nothing, or meets that edict first. The line goes to the middle of the edict's box
  (`absmin` to `absmax`), or to one of its eight corners moved `AGPLAY_CORNER_IN` toward the middle.
  It is traced through the world and its brush models alone (`MOVE_NOMONSTERS`, as AGPLAY-5.2
  traces). The server sends a client the entities in the potentially visible set of where it stands,
  which holds rooms behind doors and round corners. An agent playing by discovery knows only what
  the player sees. So a monster behind a closed door is not listed until the door opens.
- **AGPLAY-2.10** Each entity listed has `middle`, the middle of its box. The box is the edict's
  `origin` plus `mins` to `origin` plus `maxs`, the model's own size. Hexen II widens `absmin` and
  `absmax` round a brush model to hold it however it turns. The entity's `distance` is from the
  player's origin to the nearest point of that box, which the radius and the order are measured by.
  A door or a button is a brush model whose `origin` is `0 0 0` until it moves, so its client origin
  says nothing of where it is; its box does.
- **AGPLAY-2.11** A sight line (AGPLAY-2.9, AGPLAY-5.2) goes on through a brush model the
  player is never shown: one whose `modelindex` is 0 or whose `model` text is empty, which
  `SV_WriteEntitiesToClient` does not send (NET-3.2). It goes on from where it met it, that edict
  passed through, through up to `AGPLAY_SIGHT_THROUGH` of them, and stops at the next. Hipnotic's
  `func_togglewall` is such a wall: `hip_part.qc` runs `setmodel (self, self.model);` then
  `self.solid = SOLID_BSP; self.model = string_null;` ("Creates a invisible wall"); it blocks
  the player, and the player sees what stands behind it.

- **AGPLAY-2.12** The digest of AGPLAY-2.5 to AGPLAY-2.11 has `heard`: the lines the player's client
  read since the last digest given, oldest first, of the last `AGPLAY_HEARD_KEPT` it read. An empty
  line is not counted. Each has `shown`, `console` for a `svc_print` and `centre` for a
  `svc_centerprint` or the finale's text (HUD-3), and its `text` as a player reads it:
  - A console line's first byte of 1 or 2, which colours the rest and is not printed (CON-1.2), is
    dropped.
  - Each byte's top bit is cleared.
  - The console font's small yellow digits, 0x12 to 0x1B (HUD-1.4), and brackets, 0x10 and 0x11
    (HUD-1.5), are the digits and `[` and `]`. So a menu's numbered choices keep their numbers.
  - The font's rule characters, 0x1D to 0x1F, are `-`. They are the left end, middle and right end
    of the line a level's name is printed under.
  - Every other byte below a space but a line's end is dropped.

  A player reads a hint, a locked door's "You need the gold key" or a secret's message on the
  screen; an agent reads them here. A digest that is only `level` and `player` (AGPLAY-2.3) gives no
  lines, and they are given by the next that does. A new level clears neither the lines nor their
  count, which are the client's run's, not `CL_ClearState`'s level state: a line read as a level
  loads, before the next digest, is given by it.

- **AGPLAY-2.13** Each entity listed has `frame`, the frame its client was sent with it, which
  it is drawn with. A brush model's frame 1 draws its alternate textures: id's `button_wait` sets
  `self.frame = 1;` ("use alternate textures") as a button is pressed, and `button_return` sets
  it back to 0 (`buttons.qc`), so an agent sees a shot or touched button light up as a player
  does.

- **AGPLAY-2.14** The digest of AGPLAY-2.5 to AGPLAY-2.11 has `hurt`: the `svc_damage` messages the
  player's client read since the last digest given, oldest first, of the last `AGPLAY_HITS_KEPT` it
  read. Each has its `armor` and `blood` bytes, its `from` point (VIEW-4.1) and the `distance` from
  the player's origin to it. A player sees the screen flash red and the view kick away from where a
  shot came; an agent reads where it came from here, so it can turn to a foe it has not seen. The
  point is id's: `SV_WriteClientdataToMessage` (`sv_main.c`) writes `other->v.origin[i] +
  0.5*(other->v.mins[i] + other->v.maxs[i])` for the edict in `dmg_inflictor`. `ED_Free`
  (`pr_edict.c`) has set a freed edict's origin to `vec3_origin`. So a missile removed as it hits (a
  rocket, a nail, a grenade, whose box is a point) is sent as from 0, 0, 0, the world's origin. So
  is a hit by the world, as slime's and a fall's. Where such a hit came from is not known: its
  `from` and `distance` are null. `svc_damage` is as id's. A new level clears neither the hits nor
  their count, as AGPLAY-2.12's lines.
- **AGPLAY-2.15** Each entity listed whose `takedamage` is above 0 (`DAMAGE_YES` or
  `DAMAGE_AIM`) has `shot` as a foe has it (AGPLAY-5.6) and `aim` (AGPLAY-5.7), to the middle of
  its box (AGPLAY-2.10); another has neither. A shootable button, a box that explodes or a
  monster not yet a foe (one that has not seen the player) is aimed at as a foe is.
- **AGPLAY-2.16** The digest of AGPLAY-2.5 to AGPLAY-2.11 has `sounds`: the sounds the player heard
  start since the last digest given, oldest first, of the last `AGPLAY_SOUNDS_KEPT` it heard. They
  are those the player's client starts as it reads its messages (`svc_sound`, CLIENT-4.1, and a
  temporary entity's, CLIENT-6.1). Each has its `name`, the `edict` it came from (`null` for a
  temporary entity's, which comes from none), its `origin`, the `distance` from the player's origin
  to it, and `left` and `right`, the volumes `S_StartSound` starts it at: `SND_Spatialize`'s (SND-3)
  in stereo, from the view the last frame drew, as `S_Update` left the listener; a sound of the
  player's own is as loud on both sides. One whose volumes are both 0 is not heard and not listed,
  and static and ambient sounds (SND-4) are not. A player turns toward a monster that wakes, walks
  or attacks behind it; an agent reads where it is here. A new level clears neither the sounds nor
  their count, as AGPLAY-2.12's lines. A level played by a client made for it gives all that client
  has heard, read and been hurt by, whatever was given on the level before.
- **AGPLAY-2.17** How much of `heard`, `hurt` and `sounds` a digest has given is kept with a
  checkpoint and put back by its restore (AGPLAY-3.6). So the digest a `restore` answers gives again
  only what no digest had given when the checkpoint was made.
- **AGPLAY-2.18** The digest of AGPLAY-2.5 to AGPLAY-2.11 has `scores`, the frags list the player's
  screen draws with more than one client (HUD-1.5, HUD-2.2, QW-16.5, H2-24). It lists each player
  with a name, most frags first, ties in slot order. Each has its `name`, its `frags` and `you`,
  true for the player's own, which the bar brackets. A QuakeWorld spectator is not in it. In a game
  of one, where no frags are drawn, it is empty. It tells nothing else of another player: no screen
  shows what another holds.
- **AGPLAY-2.19** The entities listed (AGPLAY-2.5) take in what a shot sets off (AGPLAY-4.32)
  though the client is not sent it, when the player sees it within the radius, as a sent entity is
  seen (AGPLAY-2.9). It has `classname`, `health`, `origin`, `middle`, `distance`, `shot` and `aim`
  as a sent entity has them; its `model` is empty and its `frame` 0. id's trigger with `health` is
  such: `InitTrigger` sets "`self.modelindex = 0;`" (`triggers.qc`), so
  `SV_WriteEntitiesToClient` sends it to no client. Its brushes are drawn by the world's faces
  behind it, which a player sees and shoots: e4m3's way on opens when one is shot.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_HITS_KEPT` | 16 | this design: more hits than a fight's few seconds deal, and few enough to read |
| `AGPLAY_HEARD_KEPT` | 32 | this design: more lines than a few frames print, and few enough that an agent away for long reads the last of them |
| `AGPLAY_SOUNDS_KEPT` | 32 | this design: more sounds than a fight's second starts, and few enough to read |
| `AGPLAY_RADIUS` | 1024 | this design: the rooms around the player, so the list stays short; `radius` asks for more or less |
| `AGPLAY_CORNER_IN` | 1 | this design: a box's corner on the face of a wall or a floor is moved off it, so the line to it does not end in the wall |
| `AGPLAY_SIGHT_THROUGH` | 8 | this design: a wall seen through is rare and a row of them rarer; the limit keeps a sight line's traces few |

## AGPLAY-3 Waiting and checkpoints

**Source:** this design, over AGPLAY-1 and AGPLAY-2, VIEW-4.1 (`svc_damage`, `V_ParseDamage`),
WORLD-9 (the world copied before a frame) and QW-22 (QuakeWorld's level change).

Stepping a fixed number of frames wastes calls while a lift rises or a door opens, and an agent
that dies has to start the level again. `until` runs frames until something happens, and a
checkpoint keeps the whole game to go back to.

### Behaviour

- **AGPLAY-3.1** `advance` takes `until`, a list of 1 to `AGPLAY_MOST_CONDITIONS` conditions,
  each an object whose `on` names it: `death`, `damage`, `sound` (AGPLAY-3.11), `level_change`, `level_end`, `near`,
  `removed` and `field`. Its frames then run, the buttons held, until one of them holds or the
  frames asked for have run, whichever comes first. `until` that is not such a list, or a
  condition whose members are missing or wrong, is answered with `-32602` (invalid params) and
  nothing runs.
- **AGPLAY-3.2** The conditions are checked after each frame of the `advance`, once the player's
  client has read it, as the digest is read (AGPLAY-2.1), in the order `until` lists them. The
  first that holds ends the `advance` on that frame, the frame counted, even when it is the last
  frame asked for: its answer's `end` is that condition's `on` and `met` its place in the list,
  from 0. When none holds the `advance` ends as AGPLAY-1.6 says, and a frame that stops with a
  run error or at a breakpoint, or under which the server stops, ends it as there, the
  conditions unchecked.
- **AGPLAY-3.3** `death` holds when the digest's `player` is `dead` (AGPLAY-2.3), and `level_end`
  when it is `intermission` or `finale`. `damage` holds when the player's client read a `svc_damage`
  in the frame, the message that flashes the screen as `V_ParseDamage` reads it (VIEW-4.1), in each
  game, so damage the armour takes all of holds too. `level_change` holds on the frame a level is
  loaded under the `advance`, whatever loads it: a `changelevel`, a `restart`, `map` or a `load`.
  The digest it is answered with is then the new level's, `loading` until the client has signed on
  to it.
- **AGPLAY-3.4** `near` holds when the player's origin on the server (AGPLAY-2.5) is within
  `distance` map units, a number from 0 up, of one of these:
  - `point`, three numbers;
  - edict `edict`'s box, its nearest point between its `absmin` and `absmax`. The player's origin
    inside it is at 0 from it.

  An `edict` not in use never holds. `removed` holds when edict `edict` is not in use: free, or past
  the edicts. `field` holds when edict `edict` is in use and its field `field`, a progs' field or a
  system one, holds `value`. A number is a float's value rounded to a float, or an entity's number.
  Three numbers are a vector's. A string is a string's text or the name of the function or field it
  holds. An edict is its number on the level that runs, so after a level change it names the new
  level's.
- **AGPLAY-3.5** `checkpoint` and `restore` are bridge commands, each flagged by a capability
  (BRIDGE-2.18), that take a `name`, a string of 1 to `AGPLAY_NAME_BYTES` bytes. `checkpoint` keeps
  a copy of the running game under it:
  - the world with every entity, its globals, its random source, the console and the server's links
    to its clients with the messages on their way, as the debugger copies it before a frame
    (WORLD-9.2);
  - the player's client and each other local player's, the QuakeWorld client's own link and
    prediction included;
  - the buttons held;
  - the bots' minds.

  A copy of the same name is replaced. It is answered with the copy's `name`, its `map` and the
  server's `time`.
- **AGPLAY-3.6** `restore` puts the copy named back in place of the running game, pauses the game as
  `advance` does (AGPLAY-1.5) and answers with the digest (AGPLAY-2), read from the client put back.
  A copy of another level than the one running has that level loaded first, as `map` loads it, and
  is put back in its place once it has. A level that has not loaded in the host frame after it was
  asked for, or loaded another map, did not load. The `restore` is then answered with `-32603`
  (internal error). The edits held while paused (BRIDGE-4.4) and the debugger's copy of the frame
  are dropped; the breakpoints stay as they were last set. In the window, the local players' windows
  are the copy's players': one opened for a player who has none, and one closed for a player the
  copy has not.
- **AGPLAY-3.7** Both are carried out between two frames, after the player's client has read the
  frame that ran when they were asked, as `state` is answered (AGPLAY-2.1). What AGPLAY-3.8 refuses
  is checked again then, as that frame can stop at a statement or stop the level. A copy put back
  runs the next frames as the game ran from it: the same `input` and `advance` calls after `restore`
  give the same origins and digests, frame for frame, as they gave after `checkpoint`, in each game
  (SCN-2.5).
- **AGPLAY-3.8** The copies are kept, across levels, until the game stops or a `reload` replaces the
  progs, which drops them all, since a copy's world runs the progs it was made with. These are
  answered with `-32602` (invalid params) and nothing changes:
  - `checkpoint` or `restore` with no level running, while an `advance` or a walk (AGPLAY-4) runs or
    waits for its graph, while a stop in a spawn function holds the level's load (WORLD-9.7), or
    while a demo plays;
  - `restore` of a name not kept;
  - `checkpoint` of a new name with `AGPLAY_MOST_CHECKPOINTS` copies kept or asked for;
  - an `advance` asked for while a `checkpoint` or `restore` waits to be carried out.

  While a frame is stopped at a statement each is answered with `-32008` (stopped in frame), as
  `input` is (AGPLAY-1.1).
- **AGPLAY-3.9** `game.act` takes `until` too and passes it on; with `until` and no `frames` it
  runs at most `AGPLAY_MOST_FRAMES`. `game.checkpoint` and `game.restore` are commands of the
  registry, for the CLI and MCP: each takes the `name`, sends its bridge command and answers its
  answer; with no game running each is refused as every game command is (its precondition).
- **AGPLAY-3.10** An `advance` whose conditions hold on none of its frames (AGPLAY-3.2), one with no
  `until`, and a walk (AGPLAY-4.16) end on the frame after which the player stops playing. That is
  when the digest's `player` (AGPLAY-2.3) is `dead`, `intermission` or `finale` and was `alive`
  after the frame before. The `end` is `death` for `dead` and `level_end` for the other two, as the
  conditions of those names are called (AGPLAY-3.3). The frame is counted, with no `met`. Every
  button held is let go as it ends, as a walk's are (AGPLAY-4.10). A walk checks this before any of
  AGPLAY-4.10's ends. A player's button pressed while dead respawns it, which in single player
  restarts the level (`respawn`, `client.qc`: `localcmd ("restart\n")`), so an agent learns of the
  death before any held button does that; a walk across a level's exit would otherwise run on with
  the player moved to the intermission's camera. An `advance` that starts with the player not
  playing runs its frames.
- **AGPLAY-3.11** `sound` holds when the player heard a sound start in the frame, as AGPLAY-2.16
  lists one, that came from an edict that is a foe. A foe is counted as AGPLAY-5.5 counts one, seen
  or not: alive, a monster in coop or single player or another player in deathmatch. A sound of the
  player's own weapon, a door or an item, or of a level loaded in the frame, does not.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_MOST_CONDITIONS` | 16 | this design: more than an agent waits on at once, and few enough to check every frame |
| `AGPLAY_MOST_CHECKPOINTS` | 32 | this design: a copy holds a whole world; enough for an agent's places on a level and the levels before it |
| `AGPLAY_NAME_BYTES` | 64 | this design: a name an agent writes, not a document |

## AGPLAY-4 Walking to a place

**Source:** this design, over BOT-2 (the bots' graph and routes), BOT-3.2 (what a bot sees),
BOT-4.8 and BOT-4.27 (how a bot walks its route) and AGPLAY-1 (the player's buttons). The prior
art is Claude Plays Pokemon's `navigate_to`: code walks the path and the model chooses where.

Steering a level one button at a time costs an agent hundreds of calls a room. `goto` walks the
player there as a bot walks, holding the player's own buttons, so its moves reach the server
through each game's own client and networking; it never moves the player itself.

### Behaviour

- **AGPLAY-4.1** **Withdrawn** 2026-12-15: the command was named `go_to`; replaced by AGPLAY-4.17.
- **AGPLAY-4.17** `goto` is a bridge command flagged by a capability (BRIDGE-2.24) that takes either
  a `point`, three numbers, or an `edict` in use, and `frames`, a whole number from 1 to
  `AGPLAY_MOST_FRAMES`, `AGPLAY_MOST_FRAMES` when absent. These are answered with `-32602` (invalid
  params) and nothing changes:
  - both a point and an edict, or neither;
  - an edict not in use, or a point that is not finite;
  - `frames` out of range;
  - no level running, or a stop in a spawn function holding the load (WORLD-9.7);
  - an `advance` or a walk running, or a `checkpoint` or `restore` waiting.

  While a frame is stopped at a statement it is answered with `-32008` (stopped in frame). It pauses
  a running game as `advance` does (AGPLAY-1.5).
- **AGPLAY-4.2** **Withdrawn** 2026-12-14: an edict's place had to be within reach of its
  middle, so a wide door had none; replaced by AGPLAY-4.9.
- **AGPLAY-4.3** **Withdrawn** 2026-12-15: it named only `moveup` in water, though a walk
  dives to a place below it; replaced by AGPLAY-4.16.
- **AGPLAY-4.4** **Withdrawn** 2026-12-14: a walk to a solid edict arrived only at the graph's
  place nearest it, which can be inside it; replaced by AGPLAY-4.10.
- **AGPLAY-4.5** **Withdrawn** 2026-12-15: the command was named `go_to`; replaced by AGPLAY-4.18.
- **AGPLAY-4.18** `goto` is answered once the walk ends with the frames run, the `end`, the
  server's `time` and the state digest (AGPLAY-2.2), as `advance` is; the game stays paused.
- **AGPLAY-4.6** **Withdrawn** 2026-12-15: the commands were named `game.go_to` and `go_to`;
  replaced by AGPLAY-4.19.
- **AGPLAY-4.19** `game.goto` is a command of the registry, for the CLI and MCP, taking the
  `point` or the `edict` and `frames`; it sends `goto` and answers its answer. With no game
  running it is refused as every game command is (its precondition).
- **AGPLAY-4.7** Where a bot would press `jump` (BOT-4.7), the walk holds it only while the player's
  `flags` has `FL_JUMPRELEASED` (4096) set, and lets it go while it is clear. The game decides a
  jump by that flag, not by `button2`: id's `PlayerPreThink` (`client.qc`, Quake and QuakeWorld)
  runs `if (self.button2) { PlayerJump (); } else self.flags = self.flags | FL_JUMPRELEASED;`. Hexen
  II's (`client.hc`) runs the same with `self.flags(+)FL_JUMPRELEASED`. Each `PlayerJump` returns at
  `if ( !(self.flags & FL_JUMPRELEASED) ) return; // don't pogo stick`. It then clears the flag and
  sets `self.button2 = 0;` as the player jumps. So `button2` reads 0 straight after a jump while the
  button is still held. The client sends a move on its own frames, which in QuakeWorld are fewer
  than the host's (QW-14.9). So a button let go for one host frame alone may reach no move. Waiting
  for the flag waits for a move without jump to have been read.
- **AGPLAY-4.8** **Withdrawn** 2026-12-15: what a walk was stuck on stayed out of the routes
  after it opened, so a door shot open had `no_route` through it; replaced by AGPLAY-4.21.
- **AGPLAY-4.21** **Withdrawn** 2026-12-21: a box noted with no edict in it kept every move
  through it out of the routes until a walk to an edict arrived. A walk stuck in a fight, against
  monsters, which are no things (BOT-2.15), then left the rest of the level with `no_route`, and no
  walk could arrive. Replaced by AGPLAY-4.28.
- **AGPLAY-4.29** `goto` takes `wading`, `through` (the default, when it is absent or null) or
  `dry`; another value is refused with `-32602` (invalid params) before any frame. A dry route makes
  no move onto a place that hurts a player standing there (BOT-2.4: slime or lava) from one that
  does not. So a place reached only through one has no route (`no_route`, AGPLAY-4.31). A dry route
  from a place that hurts, as for a player who fell into slime, moves through what hurts until it
  is out, and goes back into none. A route through goes through what hurts where that is shorter
  for its weight. `game.goto` sends `wading` only when it is `dry`.
- **AGPLAY-4.28** A walk that ends `stuck` notes a box and the way the move of its route it was
  making goes, from the place it came to last to the place it walked to next. The box is that of the
  nearest edict ahead of the player that meets three conditions:
  - It is a thing (BOT-2.15) or has the `solid` `SOLID_BSP`.
  - Its box touches the player's.
  - It is neither under the player's feet nor over the player's head, as a door sunk level with the
    floor is.

  It is widened by the player's own box about its origin, so it holds every origin from which a
  player would touch it. With no such edict, the box is `AGPLAY_STUCK_REACH` each way from where the
  player is and from the point of that move nearest it. So it holds the move though the player is in
  the air, at a jump that cannot be made. The routes of later walks make none of the moves of the
  graph whose line meets a box noted going its way, less than a right angle from it, with one
  exception: when no route keeps out of them all, a route may make the moves of the boxes noted with
  no edict. The moves of a box stay out of the routes until one of these:
  - That edict moves more than `AGPLAY_STUCK_REACH`, stops being solid or is removed, as a door that
    opens or a wall switched off does.
  - A walk to an edict next ends `arrived`, as the button, door or item reached may open what it was
    stuck on.
  - A level loads or a checkpoint is restored.

  So a door that stays shut, or a corner a walk is caught on, is gone round where the graph allows,
  by none of the moves through it, while the way back stays open. A place only through a door, a
  wall or a thing has no route until it opens. A place only through a box with no edict is walked
  to through it again, as a crowd of monsters fought there may have moved or died.

- **AGPLAY-4.22** When a walk starts, or a `state` is answered, the player may stand where the graph
  has no place near. The graph is then made again from the spawns and from there (BOT-2.4), when
  both of these hold:
  - The player is on the world or in a liquid, not on an entity, which may not stay where it is.
  - The graph has places but none within `AGPLAY_PLACE_REACH` of where the player stands.

  The walk or the answer waits for it as for the first (AGPLAY-4.31, AGPLAY-5.1). So a floor the
  moves of BOT-2.4 do not lead to, as one stepped on to from a lift partway up, is walked on once
  the player has got there. The places it was made from are kept until another map is put in, and
  none is asked for twice. The graph may not be made from a place, for the map has too many places
  with it. That leaves the graph as it was, and the next is not made from that place. A player off
  the ground is on no entity, whatever its `groundentity` says, which the game leaves as it was.
- **AGPLAY-4.9** **Withdrawn** 2026-12-21: for an edict, the walk went to the place nearest the
  edict's place, so on e1m1 it went to a raised floor beside a button, not the floor before its face,
  and stopped short of it. Replaced by AGPLAY-4.31.
- **AGPLAY-4.10** The walk ends, after a frame's read, on the first of these that holds, in this
  order:

  - `level_change`: a level was loaded.
  - `damage`: the player's client read a `svc_damage` (AGPLAY-3.3).
  - `foe`: a foe comes into the player's sight, as said below.
  - `arrived`: every place of the route was come to, or the player's box touches the box of the
    edict gone to, as said below.
  - `stuck`: the player moved less than 32 units in the last two seconds (BOT-4.27).
  - `done`: every frame asked for ran.

  A foe is in sight as `foes` lists one (AGPLAY-5.5). It is a monster in coop or single player, or
  another player in deathmatch, alive, within 2048 units and 90 degrees of where the player looks.
  The line from the player's eye to the middle of its box is clear, and the player sees it by
  looking round (AGPLAY-2.9). It ends the walk when both of these hold:

  - No digest has listed it on the level (AGPLAY-4.13), or it is within `AGPLAY_KNOWN_FOE_NEAR` of
    the player's origin, the nearest point of its box.
  - That was not so after the frame before, or before the first frame.

  So a foe already in sight, however far, does not stop a walk away from it. A known one going in
  and out of sight far off stops none, and one coming back near does.

  A walk to an edict that stops a player, a thing (BOT-2.15) or `SOLID_BSP`, neither over nor under
  the player, ends `arrived` only once it has run at the nearest point of the edict's box. An
  edict's box is a unit larger each way than what stops the player, whose move against it runs its
  `touch`. So a button walked to is pressed. The walk runs at it until the first of these:

  - It has run for at least `AGPLAY_PRESS_LEAST` and its speed toward it is below
    `AGPLAY_PRESS_STOPPED`.
  - The box moves.
  - There is no floor ahead within a step of its feet.
  - It has run for `AGPLAY_PRESS_MOST`.

  A frame that stops ends the walk as `advance` ends (`error`, `breakpoint`, `no_level`,
  AGPLAY-1.6). Every button is let go as the walk ends. When it ends in a frame stopped at a
  statement, or under a load a stop in a spawn function holds, they are let go once that has ended,
  before any other `input` is held. So the console runs nothing in the middle of a frame.
- **AGPLAY-4.11** **Withdrawn** 2026-12-21: a dry route made no move onto a place that hurts,
  so a player who had fallen into slime had no route out of it. Replaced by AGPLAY-4.29.
- **AGPLAY-4.24** `goto` takes `foes`, `stop` (the default, when it is absent or null) or `pass`;
  another value is refused with `-32602` (invalid params) before any frame. A walk that passes does
  not end on `damage`, `foe` (AGPLAY-4.10) or `sound` (AGPLAY-4.20). The agent runs past foes, as a
  player does where a crowd in and out of sight would end every walk after a frame. What it met is
  in the digest after it. Every other end holds as before, `death` too (AGPLAY-3.10). `game.goto`
  sends `foes` only when it is `pass`.
- **AGPLAY-4.25** A dry route makes no leap over a place that hurts, which the player would fall into
  if it fell short (BOT-2.22). So a place reached dry only by such a leap has no route
  (`no_route`, AGPLAY-4.31). A route through may leap it.
- **AGPLAY-4.26** **Withdrawn** 2026-12-21: a walk went by what opened a shut door only as the
  graph's rules for triggers had it, so a door that a button or a mod's QuakeC opens had no route.
  Replaced by AGPLAY-4.30.
- **AGPLAY-4.30** A walk with no route to its goal (AGPLAY-4.31) may have one past the level's movers
  (BOT-11.3). Then the walk goes first to what opens the first mover in its way, and on to its goal
  after:
  - what opens a mover is a button or a trigger whose touch moves it, as the level's QuakeC has it
    (BOT-11.1, BOT-11.2), measured with the player in the game when it is first needed on a level,
    and anew for another compiled map (BRIDGE-4.15). A button pressed in as it is measured moves
    nothing. So a walk that would end `no_route` measures them again, `AGPLAY_MEASURE_AGAIN` after
    the last time at the soonest, and adds what it finds to what was known. When that is more, the
    graph is made again with it and the route is sought once more;
  - of those the walk goes to the nearest, from where the player stands, that it has a route to;
  - it walks to the button or trigger as to an edict (AGPLAY-4.10), so it presses a button and
    comes into a trigger;
  - then it walks to its goal once a route leads there, waiting for one where it stands for 5
    seconds at most. With none by then it ends `no_route`.

  A graph made before the player was in the game is made again, on the walk's own frame, with what
  the buttons and triggers open. A walk with no route past the movers either, or with no opener of
  the movers in its way, ends `no_route`.
- **AGPLAY-4.31** The walk goes along the bots' graph of the level's map (BOT-2.4). A game has
  it made the first time a walk
  asks for it, beside the game, and keeps it. It is made again when `map/swap` puts in a new map,
  even while it is being made, and the walk waits for the new map's. While it is made no frame runs;
  a map the graph cannot be made of answers `goto` with `-32603` (internal error), and a level
  loaded while it is made answers it after no frame with `end` `level_change`. An edict's place is
  the middle of its box across, 24 units above the bottom of its box, where a player's origin is
  when it stands where the edict stands (BOT-10.7). The route is the shortest from the graph's place
  nearest where the player stands to its place nearest the place gone to (BOT-2.3). That last place
  must be near and in line:
  - It is within `AGPLAY_PLACE_REACH` of the place gone to, or of an edict's box (its `absmin` to
    `absmax`). So a door wider or taller than a player is reached from the floor before it.
  - A sight line (AGPLAY-2.9) from it to the point meets nothing or stops within
    `AGPLAY_SURFACE_REACH` of the point. For an edict, one to the middle of the edict's box meets
    nothing or that edict.

  Of those, the route goes to the nearest that it leads to, so a place beside a wall is not gone to
  for a point behind it. For a point, the nearest is as BOT-2.2 weighs it. For an edict, it is the
  nearest to the edict's box, so a button is walked to from the floor before its face, not from a
  floor beside it nearer its place. With no such place, or no route, `goto` is answered at once,
  after no frame, with `end` `no_route`.

- **AGPLAY-4.32** A walk to what a shot sets off reaches it from where it can be shot, not from
  beside it. A shot sets off an entity that meets all of these:
  - its `takedamage` is above 0;
  - its `solid` is neither `SOLID_NOT` nor `SOLID_TRIGGER`, so a shot stops on it;
  - its `flags` hold neither `FL_CLIENT` nor `FL_MONSTER`.

  Such are id's button and door with `health`, which set `takedamage` to `DAMAGE_YES` and
  `th_die`, the button with no `touch` (`buttons.qc`). So is id's trigger with `health`, which
  `InitTrigger`'s caller makes "`self.solid = SOLID_BBOX;`" (`triggers.qc`). The last place of the
  route is any within `AGPLAY_SHOT_REACH` of the entity's box, not `AGPLAY_PLACE_REACH`. The place
  is in line when a line from the player's gun there (AGPLAY-5.6) to the middle of the box meets
  nothing or that entity. The walk does not run at the entity at its end (AGPLAY-4.10). So a
  button high on a wall, as e1m4's two that bring its bridge, is walked to a floor it can be shot
  from.

- **AGPLAY-4.27** A walk stuck (AGPLAY-4.10) at a door that is shut (BOT-2.23) plans its route again
  from where the player is, as AGPLAY-4.31 and AGPLAY-4.30 say, instead of ending. So a walk whose
  door shut again before the player came to it goes back by the trigger that opens it. The walk
  plans again once for each move at a door: stuck again at a door on a move it planned again from,
  it ends as stuck. A walk with no route from where the player is ends as stuck too.
- **AGPLAY-4.12** The answer of a walk that had a route (AGPLAY-4.18) has `route`:
  - its `length`, from the player's origin as the walk started through each place of the route;
  - the `straight` distance from that origin to the place or the edict's box gone to;
  - how far from it the player's origin is as the walk ends, `left` (`null` with no player).

  A person sees a long way round and how near they got; a `length` far above `straight` says the
  route goes round, and a `left` far above the place's reach says the walk stopped short.
- **AGPLAY-4.13** `goto` takes an `edict` only when a digest has listed it on the level, in its
  `entities` (AGPLAY-2.9) or its view's `foes` (AGPLAY-5.5); another edict is refused with
  `-32602` (invalid params) before any frame. What has been listed is kept with a checkpoint,
  put back with it, and forgotten when a level loads. A player knows only what it has seen, so a
  walk to an edict never leads to a key, a door or an exit the player has not found.
- **AGPLAY-4.14** An end of AGPLAY-4.10 other than `level_change` may hold after a frame in which
  the player is in the air, neither on the ground nor in water (`waterlevel` 0). It does not end the
  walk then. The first such end is kept, the walk going on with its stride. The walk ends with it at
  the first of these, unless a `level_change` ends the walk first:
  - after the first frame in which the player has landed;
  - after the walk's last frame if the player is still in the air, instead of `done`.

  While an end is kept no other is looked for, so no later end changes what the walk goes round or
  remembers (AGPLAY-4.8). A frame that stops (AGPLAY-1.6) ends it at once as before. A walk that
  ends with the player falling leaves it to land wherever its leap carries it, and the next walk to
  start from a place it was never at.
- **AGPLAY-4.23** A walk may be about to end on an end of AGPLAY-4.10 but `level_change`, or as
  AGPLAY-4.20 says, with the player on the ground running across at `AGPLAY_STOPPED` or faster. It
  then goes on until the player is slower, for `AGPLAY_STOP_MOST` seconds at most, and ends with
  that end then, or after its last frame. Meanwhile its view faces the way it moves, and it holds
  `back` and `speed`. While it stops no other end is looked for, as in AGPLAY-4.14. A player let go
  at a full run, 320, slides about 70 units on, off the ledge it was to stand on; stopped so it goes
  about 15.
- **AGPLAY-4.15** A walk may be asked for while the player is in the air, neither on the ground nor
  in water. It starts its route (AGPLAY-4.31) from the graph's place nearest where the player will
  land. That is the point where the player stands, moved down by how far a line traced straight down
  finds the floor below the bottom of its box. The line goes from its origin through
  `AGPLAY_LANDING_DEPTH` units, passing through the player and meeting the world, a brush model or
  another edict. With no floor met, or a trace that fails, it starts from where the player stands,
  as on the ground.
- **AGPLAY-4.16** Each frame of the walk is a frame of an `advance` (AGPLAY-1.5). Once the player's
  client has read it (AGPLAY-3.7), the walk takes the places of its route the player has come to and
  makes its stride toward the next as a bot does (BOT-4.8). It turns the player's view to face the
  place, level (AGPLAY-1.3), and holds:
  - `forward` and `speed`;
  - `jump` for a ledge or a gap;
  - `moveup` waist deep in water below the place, and `movedown` waist deep above it;
  - nothing while it waits on a lift going up.

  Every other button is let go (AGPLAY-1.2). The first stride is made as the walk starts, before its
  first frame; a walk that would end then (AGPLAY-4.10), at its place already or a foe in sight,
  ends after no frame.
- **AGPLAY-4.20** A walk ends `sound` when `sound` would hold (AGPLAY-3.11) for a foe the player
  does not see as `foes` lists one (AGPLAY-5.5), whether a digest has listed it or not. Such a foe
  is a monster that wakes or attacks behind the player or round a corner. A foe whose sound a digest
  has told on the level (AGPLAY-2.16) is known. It ends a walk again only with a sound from within
  `AGPLAY_KNOWN_FOE_NEAR` of the player's origin when none told was from so near. So the idle sounds
  of one monster do not end every walk. What was told is kept with a checkpoint, put back with it,
  and forgotten when a level loads. In QuakeWorld, where the client goes on (QW-22.4), the next
  level's first digest gives a sound of the level before. That sound is not of the edict that has
  its number there. It is checked after `foe` and before `arrived` in AGPLAY-4.10's order, and is
  kept in the air as AGPLAY-4.14 keeps an end.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_STUCK_REACH` | 16 | this design: half a player's width (`VEC_HULL_MIN` to `VEC_HULL_MAX`, 32 units across), so a box about where a player was stuck on the world is as wide as the player |
| `AGPLAY_LANDING_DEPTH` | 4096 | this design: deeper than any fall a level holds below a jump the graph makes, and the world's size in id's maps |
| `AGPLAY_KNOWN_FOE_NEAR` | 256 | this design: a monster this near reaches the player within a second or so (a knight runs at about 300 units a second), so a walk stops to fight it before it strikes. One listed farther off ends no walk as it weaves in and out of sight |
| `AGPLAY_PRESS_LEAST` | 0.1 | this design: the seconds a move made takes to reach the server and run, so a player already against a button presses it |
| `AGPLAY_PRESS_MOST` | 1 | this design: the seconds in which a running player crosses `AGPLAY_PLACE_REACH` several times over, so one that is not stopped by then is held off by something else |
| `AGPLAY_PRESS_STOPPED` | 10 | this design: units a second, a small part of the 320 a player runs at and the speed below which a walker is taken to be caught on a corner (BOT-4.8) |
| `AGPLAY_MEASURE_AGAIN` | 5 | this design: seconds of the server's time, longer than the 1 a button with no `wait` stays in ("`if (!self.wait) self.wait = 1;`", `buttons.qc`), so walks asked for one after another measure once |
| `AGPLAY_STOPPED` | 100 | `sv_stopspeed` (`sv_phys.c`: `{"sv_stopspeed","100"}`), below which `SV_UserFriction` takes a fixed 400 a second off, which stops a player within 13 units |
| `AGPLAY_STOP_MOST` | 0.25 | this design: twice as long as a player at 320 takes to stop, so one that a push or a slope keeps moving is let go |
| `AGPLAY_SHOT_REACH` | 2048 | id's `FireBullets` (`weapons.qc`): "`traceline (src, src + direction*2048, FALSE, self);`", as far as a bullet goes |
| `AGPLAY_PLACE_REACH` | 64 | this design: four of the graph's 16-unit steps, so a point given on the floor, below where a player's origin is, or beside a wall still has a place; a place farther off is somewhere else |

## AGPLAY-5 What the player sees

**Source:** this design, over BOT-2 (the bots' graph), AGPLAY-2 (the state digest) and
AGPLAY-4.31 (the graph a walk is made on). Decided by Justin on 2026-12-14: an agent plays a
level by discovery, from what the player sees, never from the map's entities. The prior art is
the frontier exploration of robot mapping (Yamauchi, 1997): go to the nearest edge between what
has been seen and what has not.

The entities the client was sent (AGPLAY-2.6) show monsters, items, keys and doors, but not
where the level goes on, and an exit's trigger is never sent. The view lists the places the
player can see and whether it has been there, so an agent explores the nearest it has not, and
the turbulent surfaces it can see, whose look marks slipgates and liquids.

### Behaviour

- **AGPLAY-5.1** The digest of a level that plays, whose player is alive, dead, at an intermission
  or at the finale (AGPLAY-2.3), has a `view`: `null` while the bots' graph of the level's map is
  being made, or when the map gives none (AGPLAY-4.31); otherwise an object of `places`, `surfaces`
  and `foes`. `state`, and a `restore` that put its copy back (AGPLAY-3.6), have the graph made as a
  walk does when the game has none. They are answered once it is made or could not be, what was
  asked after them waiting behind them. A `restore` refused is answered as before. A map whose graph
  could not be made has none made again until a map loads. So the next `state` is answered at once
  with a `null` view, and a walk is answered with `-32603` (internal error, AGPLAY-4.31) without
  waiting on one. The bridge client waits `AGPLAY_GRAPH_WAITS` times as long as for another request
  for the answer to a `state`, a `restore` or a `goto`, so a large map's graph is made before it
  gives up.
- **AGPLAY-5.2** The level is cut into cubes of `AGPLAY_VIEW_CELL` units on a side, from the map's
  origin. A cube holding a place of the graph is seen by one place, the place of the graph in it
  nearest its middle. The place is chosen among those that do not hurt a player standing there
  (BOT-2.4) when the cube has any, and otherwise among those that do. No place is chosen while what
  bears a player there is away (BOT-2.7), as a bridge drawn back into a wall is. `places` lists the
  cubes whose place is within the digest's radius of the player's origin and in sight. A place is in
  sight when
  the line from the player's eye, its origin raised by its `view_ofs`, to the place raised by the
  same, meets nothing in the world or its brush models (`MOVE_NOMONSTERS`, WORLD-8.4). So a closed
  door hides what is behind it. A cube is not listed while a thing (BOT-2.15) stands on its place.
  Each has its `point`, its `distance` from the player's origin, whether it is `visited` and whether
  it `hurts` (BOT-2.4); nearest first, then by point.
- **AGPLAY-5.3** A cube is visited once the player stood in it after a frame's read while the graph
  was
  made, from the frame the graph came on. Where the player stands is 24 units above its feet, as a
  place of the graph is. Once a walk to a point `arrived`, the cube of the place that the walk ended
  at is visited too, because the player may stop beside that place in another cube. What was visited
  is kept with a
  checkpoint and put back by its restore (AGPLAY-3.6), and forgotten when a level loads.
- **AGPLAY-5.4** `surfaces` lists the world's faces whose texture name begins with `*`, by `kind`:
  `teleport` when it begins with `*tele`, `lava` with `*lava`, `slime` with `*slime` and `water`
  otherwise. For each kind, a cube holding the middle of such faces is seen by the face whose middle
  is nearest the cube's middle. It is listed when that middle is within the radius and in sight. It
  is in sight when the line from the player's eye to it meets nothing, or stops within
  `AGPLAY_SURFACE_REACH` units of it. Each has its `kind`, `point` and `distance`; nearest first,
  then by point.
- **AGPLAY-5.5** `foes` lists, in edict order, the foes the player sees as a walk sees one
  (AGPLAY-4.10, BOT-3.2):
  - It is a monster in coop or single player, or another player in deathmatch, alive.
  - It is within 2048 units and 90 degrees of where the player looks.
  - The line from the player's eye to the middle of the foe's box is clear.
  - The player also sees it by looking round (AGPLAY-2.9): its client was sent it and a sight line
    reaches its box.

  So `foes` lists no foe that `entities` would not list within its radius. Each has its `edict`,
  `classname`, `health`, the `middle` of its box in the world (`absmin` to `absmax`) and its
  `distance`, from the player's origin to the nearest point of that box, whatever the digest's
  radius. So the `foe` that ended a walk is named and found, as far off as it is seen.
- **AGPLAY-5.6** Each foe of AGPLAY-5.5 has `shot`. It is decided by the line from the player's gun,
  its origin raised `AGPLAY_GUN_HEIGHT`, to the middle of the foe's box. The line is traced through
  the world, its brush models and every body but the player's (`MOVE_NORMAL`, as BOT-1.6 traces):
  - `clear` when it meets nothing or that foe first.
  - `blocked` when it meets anything else first.
  - `null` when the line could not be traced.

  A player sees a monster over a ledge from the eye, 22 units up (`client.qc`'s `self.view_ofs = '0
  0 22';`), while the gun fires from lower. The rerelease's `weapons.qc` launches nails from
  `self.origin + '0 0 16'` and rockets from `self.origin + v_forward*8 + '0 0 16'`. It fires the
  shotgun's pellets from `src_z = self.absmin_z + self.size_z * 0.7;`, 15.2 units up for a player's
  box. So a foe seen but `blocked` takes no shot until the player moves.
- **AGPLAY-5.7** Each foe of AGPLAY-5.5 has `aim`: the pitch and yaw, in whole degrees, that a
  `turn` `to` (AGPLAY-1.3) sets to point the player's gun at it. The gun is the player's origin
  raised `AGPLAY_GUN_HEIGHT`. It is pointed nearest the middle of the foe's box once the move
  carries the angles. The yaw is from 0 up to 360. Of the whole degrees within `AGPLAY_AIM_SEARCH`
  of the line's own angle, it is the one whose angle as the server reads it is nearest the line's.
  Of several as near it is the first from the lowest. The angle changes on its way:
  - The client keeps the yaw with `anglemod` (INPUT-2.3).
  - Quake's move carries an angle as `MSG_WriteAngle` writes it, `MSG_WriteByte (sb,
    ((int)f*256/360) & 255);` (`common.c`): whole degrees cut toward 0, then a step of 360/256 cut
    toward 0 (PHYS-9.6).
  - Hexen II's move carries it to the nearest step (H2-17.9).
  - QuakeWorld's move carries it in 65536 steps (QW-11.5).

  A line 6.6 degrees up in Quake arrives as 5.625. So a shot aimed along the line from the eye, 22
  units above the origin (`client.qc`'s `self.view_ofs = '0 0 22';`), lands low twice over: the gun
  is below the eye, and the move's angle is cut toward level.
- **AGPLAY-5.8** Each foe of AGPLAY-5.5 has `blocks`: whether a move into it is clipped. It is
  false when the foe's `solid` is `SOLID_NOT` or `SOLID_TRIGGER`. id links an edict with
  `SOLID_NOT` nowhere: "`if (ent->v.solid == SOLID_NOT)`" then "`return;`" (`SV_LinkEdict`,
  `world.c`). It links one with `SOLID_TRIGGER` only among the triggers. `SV_ClipToLinks` clips a
  move against the rest. So a foe the game has put down for a while, as id's zombie is after two
  hits ("`// hit again, so drop down`", `zombie_pain`, `zombie.qc`), is walked through until it
  gets up.
- **AGPLAY-5.9** `state` takes an optional `look`, `wide` or `close`, and `wide` when absent. Any other
  `look` is answered with `-32602` (invalid params). With `close`, `places` lists the level by cubes of
  `AGPLAY_CLOSE_CELL` units on a side, and is otherwise as AGPLAY-5.2 has it. A close cube is visited
  by the rule of AGPLAY-5.3, so a cube of a wide look may be visited while close cubes in it are
  not. A close look finds what a wide one passes over: a doorway, or a corner, in a cube the player
  has crossed. `look` changes nothing else in the digest. `game.state` takes `look` and sends it.

- **AGPLAY-5.10** A cube is listed too, seen or not, when a `trigger_push` carries the player to a
  place in it (BOT-2.32) from a place in another cube that is within the radius and in sight, as
  AGPLAY-5.2 has it. A wind has no face to see, and a person finds where it leads by stepping or
  jumping into it. e3m5's way on is a wind tunnel, whose top, 1500 up, is not in sight from its
  foot. Nothing else of the digest lists the tunnel.

### Constants

| Name | Value | Source |
| --- | --- | --- |
| `AGPLAY_GRAPH_WAITS` | 20 | this design: ten minutes of the client's 30 seconds; the graph's search stops at 4,000,000 places and states, which r1m1 reached in 180 seconds of a release build before its places shared one lattice |
| `AGPLAY_VIEW_CELL` | 128 | this design: a little over a doorway's width and a room's height apart, so a room is a few places to go to and a corridor's turn is one |
| `AGPLAY_CLOSE_CELL` | 32 | this design: as far across as a player's box, two places of the graph |
| `AGPLAY_SURFACE_REACH` | 8 | this design: a line that stops on the face itself, which a solid face's texture does, still sees it |
| `AGPLAY_AIM_SEARCH` | 4 | this design: two of a Quake move's byte steps of 360/256 degrees, and one for the whole degree an angle is cut to first, so the nearest of the steps either side is among them |
| `AGPLAY_GUN_HEIGHT` | 16 | the rerelease's `weapons.qc`: `launch_spike (self.origin + '0 0 16', dir);`, the height its nails and rockets leave from |

## AGPLAY-6 A bot's mind looks for the exit

**Source:** this design (ADR-0036). A bot in a level finds its own way through it by what it has seen
(BOT-4, [NAV-6](navigation.md)). One that is there to leave looks for the exit (BOT-4.25). This lends
its mind to the player, so that a level can be shown to have a way out that a player finds.

### Behaviour

- **AGPLAY-6.1** `find_exit` is a bridge command flagged by a capability (BRIDGE-2.24). It takes
  `frames`, a whole number from 1 to `AGPLAY_MOST_FRAMES`, `AGPLAY_MOST_FRAMES` when absent. It is
  answered with `-32602` (invalid params) as an `advance` is (AGPLAY-1.5), and with `-32603` (internal
  error) when the level's compiled map has no areas to go about in (NAV-1). In a QuakeWorld game it is
  answered with `-32005` (unsupported): QuakeWorld is played for frags, and its player's moves reach the
  server a frame late (QW-14.9), which the mind's trials do not count on. In all these cases nothing
  changes. The game is paused first if it ran. `game.find_exit` is its command of the registry, for the
  CLI and MCP.
- **AGPLAY-6.2** The player is played by the mind of a bot that is in the level to leave it (BOT-4.25),
  at the skill of the `skill` setting. It knows only what the player has seen while the mind played it.
  It fights the foes that it meets (BOT-3, BOT-6). When the player is dead it presses fire until the game
  has it begin again (BOT-3.3). After a frame's read it ends on the first of these that holds:
  1. `death` or `level_end`, as AGPLAY-3.10 has them;
  2. `level_change`: a level was loaded;
  3. `done`: the frames asked for have run;
  4. `no_route`: the mind has found no way out from where the player is (BOT-4.28). A person would type
     `kill` there. That is left to the agent.

  The answer is that of an `advance` (AGPLAY-1.6, AGPLAY-2.2).
- **AGPLAY-6.3** The mind's move goes out as the move of the player's own client, in place of the one
  that the held buttons make. The view turns to where the mind looks. The buttons that the agent holds
  stay held.
- **AGPLAY-6.4** What the mind knows of the level is kept from one `find_exit` to the next. A
  checkpoint keeps it and its restore puts it back (AGPLAY-3.5, AGPLAY-3.6). It is forgotten when a
  level loads.
