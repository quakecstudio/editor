# The IDE bridge protocol

Prefix: `BRIDGE` (registered in [`README.md`](README.md)). IDs follow the rules there: never
renumbered, never reused, withdrawn rather than deleted.

The protocol the IDE's bridge client (`qs-engine`, P3-06) speaks to the preview host
(`apps/quakec-engine`, P3-02) over a local socket. Its messages are versioned JSON. They carry the
host's events (a progs loaded, an edict spawned, a breakpoint hit) and the client's commands
(reload, step, inspect, set a field). It is this project's own design, after the [Debug Adapter
Protocol](https://microsoft.github.io/debug-adapter-protocol/) (requests, responses and events,
capabilities announced at initialization) carried the way the [Language Server Protocol
3.18](../../specs/lsp/3.18/specification.md) carries JSON-RPC 2.0
(`specs/lsp/3.18/specification.md`, "Base Protocol"). Its schemas are in
[`bridge-schema/`](bridge-schema/), JSON Schema 2020-12, one file per message, with an example
instance of each under `bridge-schema/examples/`; the tests in
`crates/qs-tests/tests/it/bridge_schema.rs` hold the schemas, the examples and this document to each
other.

Requirements: ENG-1, ENG-2 and ENG-14 ([`../../plan/requirements.yaml`](../../plan/requirements.yaml)).
Issue: [#89](https://github.com/quakecstudio/editor/issues/89) (P3-01).

## BRIDGE-1 Transport and framing

**Source:** this design; JSON-RPC 2.0 (`specs/jsonrpc/2.0/specification.html`); LSP 3.18,
"Base Protocol": "The base protocol consists of a header
and a content part (comparable to HTTP). The header and content part are separated by a
'\r\n'." and "Content-Length | number | The length of the content part in bytes. This header
is required."

### Behaviour

- **BRIDGE-1.1** The client launches the host with `-bridge <path>` and the host listens at
  `<path>`: a Unix domain socket on macOS and Linux, a named pipe `\\.\pipe\<name>` on
  Windows. The host serves one client; a second connection is closed at once. The host exits
  when the client's connection closes.
- **BRIDGE-1.2** Each message is a header part and a content part as LSP's base protocol
  frames them: header fields `Name: value` each ended by `\r\n`, an empty line, then the
  content. `Content-Length` is required and gives the content's length in bytes;
  `Content-Type`, when present, is `application/vscode-jsonrpc; charset=utf-8`, the only
  encoding, and any other is refused by closing the connection. The header is ASCII.
- **BRIDGE-1.3** The content is one JSON-RPC 2.0 object: a request (`method` and `id`), a
  notification (`method`, no `id`) or a response (`id` with `result` or `error`). Batches
  (a JSON array) are not supported: one is answered with `-32600` (invalid request) and no
  message is read from it. An `id` is an integer or a string the sender chooses; the host's
  own requests, if any, use ids the client never does, since the client numbers from 1 and
  the host from -1 downward.
- **BRIDGE-1.4** The envelope is `bridge-schema/message.json`: `jsonrpc` is `"2.0"`. There are three
  kinds of message:
  - A request has `method` and `id` and no `result`.
  - A notification has `method` and no `id`.
  - A response has `id`, exactly one of `result` and `error`, and no `method`. An error has an
    integer `code`, a `message` and an optional `data`.

  A response's `id` is `null` only when the request's could not be read (a parse error or an invalid
  request), as JSON-RPC 2.0, section 5, requires: "If there was an error in detecting the id in the
  Request object (e.g. Parse error/Invalid Request), it MUST be Null."

## BRIDGE-2 The session

**Source:** this design; DAP's `initialize` request and capabilities.

### Behaviour

- **BRIDGE-2.1** The client's first request is `initialize`, with the protocol version it
  speaks and its name and version (`initialize.params.json`). Any other request before it is
  answered with `-32003` (not initialized) and any notification before it is ignored.
- **BRIDGE-2.2** The host answers `initialize` with the protocol version it speaks, its own
  name, version and engine, and its capabilities (`initialize.result.json`). The host sends no
  event before it has answered.
- **BRIDGE-2.3** **Withdrawn** 2026-11-06: its list of capability-flagged commands gained
  `window/place` (ENG-9); replaced by BRIDGE-2.6.
- **BRIDGE-2.4** **Withdrawn** 2026-11-06: the version this document describes is `1.1`;
  replaced by BRIDGE-2.7.
- **BRIDGE-2.5** `shutdown` (no parameters, result `null`) asks the host to stop its game and
  answer; the client then closes the connection, which ends the host (BRIDGE-1.1). A client
  that closes without `shutdown` ends it too.
- **BRIDGE-2.6** **Withdrawn** 2026-11-14: the capability-flagged commands gained `map/swap`;
  replaced by BRIDGE-2.10.
- **BRIDGE-2.7** **Withdrawn** 2026-11-11: the version this document describes is `1.2`;
  replaced by BRIDGE-2.8.
- **BRIDGE-2.8** **Withdrawn** 2026-11-14: the version this document describes is `1.3`;
  replaced by BRIDGE-2.9.
- **BRIDGE-2.9** **Withdrawn** 2026-11-20: the version this document describes is `1.4`; replaced
  by BRIDGE-2.11.
- **BRIDGE-2.10** **Withdrawn** 2026-12-13: the capability-flagged commands gained `input` and
  `advance` (AGPLAY-1); replaced by BRIDGE-2.12.
- **BRIDGE-2.11** **Withdrawn** 2026-12-13: the version this document describes is `1.5`; replaced
  by BRIDGE-2.13.
- **BRIDGE-2.12** **Withdrawn** 2026-12-13: the capability-flagged commands gained `state`
  (AGPLAY-2); replaced by BRIDGE-2.14.
- **BRIDGE-2.13** **Withdrawn** 2026-12-13: the version this document describes is `1.6`; replaced
  by BRIDGE-2.15.
- **BRIDGE-2.14** **Withdrawn** 2026-12-13: the capability-flagged commands gained `checkpoint`
  and `restore` (AGPLAY-3); replaced by BRIDGE-2.16.
- **BRIDGE-2.15** **Withdrawn** 2026-12-13: the version this document describes is `1.7`; replaced
  by BRIDGE-2.17.
- **BRIDGE-2.16** **Withdrawn** 2026-12-14: the capability-flagged commands gained `go_to`
  (AGPLAY-4); replaced by BRIDGE-2.18.
- **BRIDGE-2.17** **Withdrawn** 2026-12-14: the version this document describes is `1.8`; replaced
  by BRIDGE-2.19.
- **BRIDGE-2.18** **Withdrawn** 2026-12-15: the capability-flagged walk was named `go_to`; replaced
  by BRIDGE-2.24.
- **BRIDGE-2.20** **Withdrawn** 2026-12-24: the capabilities had no `find_exit`; replaced by
  BRIDGE-2.24.
- **BRIDGE-2.24** The capabilities are one boolean per capability-flagged command (BRIDGE-4.9):
  every command but `initialize`, `shutdown` and `inspect`, so a host built without reload
  (P3-03), debugging (P3-04), an ENG-14 command or an agent's play (AGPLAY-1 to AGPLAY-4, AGPLAY-6) says so:
  `reload`, `breakpoint/set`, `breakpoint/clear`, `step`, `console`, `pause`, `resume`,
  `field/set`, `pick`, `entity/spawn`, `entity/remove`, `entity/edit`, `player/spawn_at`,
  `screenshot`, `evaluate`, `window/place`, `map/swap`, `input`, `advance`, `state`,
  `checkpoint`, `restore`, `goto` and `find_exit`. A command whose flag is absent or `false` is answered with
  `-32005` (unsupported); the client shows it disabled.
- **BRIDGE-2.19** **Withdrawn** 2026-12-15: `1.8` added the walk as `go_to`; replaced by
  BRIDGE-2.25.
- **BRIDGE-2.21** **Withdrawn** 2026-12-15: the version this document describes is `2.0`; replaced
  by BRIDGE-2.25.
- **BRIDGE-2.22** **Withdrawn** 2026-12-16: the version this document describes is `2.1`; replaced
  by BRIDGE-2.25.
- **BRIDGE-2.23** **Withdrawn** 2026-12-24: the version this document describes is `2.2`; replaced
  by BRIDGE-2.25.
- **BRIDGE-2.25** A protocol version is `major.minor` in decimal. The host accepts a client whose
  `major` is its own and answers with its own version; a different `major` is answered with `-32001`
  (incompatible version) and the host closes the connection. A client reading a higher `minor` than
  it knows proceeds; it ignores what it does not know (BRIDGE-6). This document describes version
  `3.0`. The versions are:
  - `1.1` added `window/place` (BRIDGE-6.3).
  - `1.2` spawns an entity in play as at the map's load (BRIDGE-4.12).
  - `1.3` added `map/swap` (BRIDGE-4.14).
  - `1.4` gave `player/spawn_at` its `room` member and its result's `origin` (BRIDGE-4.19).
  - `1.5` added `input` and `advance` (AGPLAY-1).
  - `1.6` added `state` and the state digest in `advance`'s result (AGPLAY-2).
  - `1.7` added `advance`'s `until`, `checkpoint` and `restore` (AGPLAY-3).
  - `1.8` added the walk as `go_to` (AGPLAY-4).
  - `2.0` renamed it `goto` (AGPLAY-4.17) and gave it `wading` (AGPLAY-4.11). So a `1.8` client,
    which asks for `go_to`, is refused.
  - `2.1` added the digest's `sounds` (AGPLAY-2.16) and the `sound` condition and walk end
    (AGPLAY-3.11, AGPLAY-4.20).
  - `2.2` gave `goto` its `foes` (AGPLAY-4.24).
  - `3.0` added `find_exit` (AGPLAY-6), and took `wading` from `goto` (AGPLAY-4.29) and `stuck` from
    the ends of its walk (AGPLAY-4.28). So a `2` client, which may ask for them, is refused.

## BRIDGE-3 Events

**Source:** this design; ADR-0004, "What the bridge needs": "hooks in `PR_LoadProgs` (progs
loaded), `ED_Alloc` and `ED_Free` (edict spawned and removed), the field writes in the
interpreter (edict changed), `PR_RunError` (QC error) and the statement loop of
`PR_ExecuteProgram` (breakpoints and stepping)".

An event is a notification from the host. Each carries `time`, the server's clock in seconds
(`sv.time`) when it happened, except `console/line` outside a game.

### Behaviour

- **BRIDGE-3.1** The events, each with the schema of its parameters under
  `bridge-schema/event.<name>.json` (`/` as `.`):

  | Method | When | Carries |
  | --- | --- | --- |
  | `progs/loaded` | a progs.dat is loaded or reloaded | its path, CRC, version, the counts of functions, globals and fields, whether a `.lno` was found, and the VM time |
  | `map/loaded` | a map's entities are spawned | the map name and the number of entities |
  | `edict/spawned` | an edict is allocated (`ED_Alloc`) | its number and classname |
  | `edict/changed` | an edict's fields were written during a server frame | its number and each changed field with its new value, once per frame (BRIDGE-3.2) |
  | `edict/removed` | an edict is freed (`ED_Free`) | its number |
  | `edict/picked` | a click in the paused game's window hits an edict (BRIDGE-3.5) | its number |
  | `qc/error` | the VM stops with a run error (`PR_RunError`) | the message, where it stopped and the stack |
  | `breakpoint/hit` | execution reaches a breakpoint | the breakpoint's id, where, and `self` |
  | `console/line` | the host prints a line | the text and its level |
  | `state/changed` | the game pauses or resumes | the state, why, and where it paused |

- **BRIDGE-3.2** The host sends `edict/changed` at most once per edict per server frame,
  after the frame, with every field written during it and its value then; a field written
  back to its old value is still listed. While paused, a field set by the client (BRIDGE-4.4)
  is reported when it is applied.
- **BRIDGE-3.3** A `breakpoint/hit` or `qc/error` is followed by `state/changed` to `paused`
  with the matching reason; `step` ends with `state/changed` to `paused` with reason `step`
  at the new location; `resume` sends `state/changed` to `running`. A `reload` while paused
  keeps the host paused and sends `progs/loaded` then `state/changed` with reason `reload`.
- **BRIDGE-3.4** A location names the function and, when the progs has a `.lno` (LNO-1),
  the file and line and the statement index; without one it names the function alone.
- **BRIDGE-3.5** While the game is paused, a primary click in its window traces from the eye through
  the clicked point as `pick` does (BRIDGE-4.9). When the trace hits an edict, it sends
  `edict/picked` with it. The click neither captures the mouse nor runs a frame. A click that hits
  no edict sends nothing. A running game's click captures the mouse as before.
- **BRIDGE-3.6** A host started with `--paused` pauses once the map it starts on has loaded, before
  a server frame runs after the load. Its first `state/changed` is to `paused` with reason `pause`,
  which the client that connects is sent. `resume` or `step` goes on from there. Every entity is
  then where the map put it, so a frame drawn shows the map before a monster has seen the player. A
  map loaded later, by a level change or the `map` command, is paused when the game was and runs
  when it ran, with no `state/changed` for it. With no bridge `--paused` does nothing, since nothing
  could resume the game.
- **BRIDGE-3.7** `console/line` carries what the player's console prints, in the frames it is
  printed, whatever the game. Under Quake and Hexen II that includes the text the server sends the
  player, `svc_print`, as `bprint` and `sprint` send it. The preview host's Quake and Hexen II
  servers print none of that on a console of their own. QuakeWorld's server prints its broadcasts on
  its own console (`QW/server/sv_send.c` at
  `id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d`, `SV_BroadcastPrintf`: "`Sys_Printf
  ("%s", string); // print to the console`"), whose lines are sent, so the client's copy is not sent
  again. So `engine.console` and `game.add_bot` answer what the game printed in the three games.
- **BRIDGE-3.8** A `console/line` is one line of the console, as `Con_Print` reads the text
  (CON-1.2). The pieces of text the server prints join until a line feed ends the line. A print
  that holds several line feeds makes a line for each. The text after the last line feed waits
  for the rest of its line. A first byte of 1 or 2 in a print is no character (CON-1.2). So
  QuakeC that prints a line in pieces, such as `sprint (self, "health ")` then
  `sprint (self, ftos (self.health))` then `sprint (self, "\n")`, makes one line.
- **BRIDGE-3.9** The client keeps the events it has not read in a store whose size does not grow
  with the time it goes unread. So an IDE whose window is hidden, and draws no frames, does not
  fill its memory with a running game's events. The store keeps them in their order, with two
  exceptions:
  - An edict's `edict/changed` merges into its unread `edict/changed`, when no `edict/spawned` or
    `edict/removed` of that edict came between them. A field in both takes the later value, and the
    event takes the later time.
  - Only the last 1000 `console/line` events are kept, as many as the IDE's console shows.

## BRIDGE-4 Commands

**Source:** this design; ENG-1, ENG-9 and ENG-14.

A command is a request from the client, answered with a result on success or an error
(BRIDGE-7). The parameters and results are under `bridge-schema/<name>.params.json` and
`<name>.result.json` (`/` as `.`).

### Behaviour

- **BRIDGE-4.1** **Withdrawn** 2026-11-06: the bridge client gained docking (ENG-9),
  `window/place`; replaced by BRIDGE-4.9.
- **BRIDGE-4.2** A command's parameters are validated against its schema before it runs; a
  message that fails is answered with `-32602` (invalid params) and nothing runs.
- **BRIDGE-4.3** `step`, `inspect` with `stack` and `evaluate` need the host paused; while
  running they are answered with `-32002` (not paused) and nothing changes. `inspect` with
  `edict`, `globals` or `entities` runs at any time and reads the state between two server
  frames, never during one.
- **BRIDGE-4.4** `field/set` and `entity/edit` while paused are applied in order when the
  game resumes, and their results say `on_resume`; while running they apply before the next
  server frame and say `now`. A value of a type other than the field's is answered with
  `-32006` (bad value) and not applied.
- **BRIDGE-4.5** An edict number that is not in use is answered with `-32004` (no such
  edict); a breakpoint id the host does not hold, or a file and line with no statement, with
  `-32007` (no such breakpoint). A file path is relative to the project's root, as the `.lno`
  and the compiler name files.
- **BRIDGE-4.6** A frame may be stopped at a statement (`breakpoint/hit`, or a step that stopped).
  `entity/spawn`, `entity/remove`, `player/spawn_at` and `console` are then answered with `-32008`
  (stopped in frame) and nothing changes. Going on replays the frame from the world before it, which
  would drop their changes. `field/set` and `entity/edit` are held as BRIDGE-4.4 says.
- **BRIDGE-4.7** While a frame is stopped at a statement, `reload` is answered with `-32008` too,
  for the same reason.
- **BRIDGE-4.8** `reload` reads its `progs`: a host path when absolute and otherwise a name on the
  game's search path. With no `progs` it reads the name the running progs was read by. It reads its
  `.lno` beside it, with the extension `lno`. A name that is not there is answered with `-32602`
  (invalid params) and nothing changes. The progs is loaded over the map as WORLD-10 says; each
  breakpoint is resolved again at the file and line it was set at, and one that no longer resolves
  is cleared, its id listed in the result's `breakpoints_cleared`. The changes the old progs made
  are reported first; the migration's own writes are not changes. The result is WORLD-10.5's report:
  `migrated`, `lost` and `added`, each change its `name`, `kind` and `reason`, and the VM time.
- **BRIDGE-4.9** Every operation of the bridge client (ENG-1, ENG-9, ENG-14) maps to a command,
  and every command to one of them:

  | Operation | Method | Flagged | Does |
  | --- | --- | --- | --- |
  | launch | none | | the client starts the host process with its arguments (P3-06); the session starts with `initialize` (BRIDGE-2) |
  | reload | `reload` | yes | loads the progs named, or the running one's path again, keeping the map, migrating globals and fields by name and type (P3-03); the result counts what migrated and lists what was lost and why |
  | set_breakpoint | `breakpoint/set`, `breakpoint/clear` | yes | `breakpoint/set` puts a breakpoint at a source line, resolved through the `.lno` to the first statement on that line of the file; the result names it and where it landed; `breakpoint/clear` removes one by id |
  | step | `step` | yes | runs one statement (`statement`), into the next call (`in`), to the next statement of this function (`over`), to the caller (`out`) or to the end of the server frame (`frame`); the host must be paused (BRIDGE-4.3) |
  | inspect | `inspect` | no | an edict's classname and every field with its value (`edict`), every named global (`globals`), the call stack (`stack`, paused only) or the list of edicts in use with classname, model and origin (`entities`) |
  | watch | `evaluate` | yes | the value of a QuakeC expression: a global, a field path such as `self.owner.health`, or a constant, in the frame given (paused only) |
  | console | `console` | yes | runs a console command; its output comes back as `console/line` events |
  | screenshot | `screenshot` | yes | the frame the host last drew, or draws for the size asked, as a PNG in base64 |
  | pause, resume | `pause`, `resume` | yes | stop and start the server clock; the state events follow (BRIDGE-3.3) |
  | set field | `field/set` | yes | writes one field of an edict with a typed value; while paused it is applied when the game resumes (`on_resume`), else at once (`now`) |
  | pick | `pick` | yes | the edict under a point of the host's window, `x` and `y` as fractions of its width and height from the top left, and the point hit; no edict when the ray hits the world or nothing |
  | spawn entity | `entity/spawn` | yes | spawns an edict of a classname with the key-values given, as a map entity is spawned (EDICT-8, BRIDGE-4.12); the result is its number |
  | remove entity | `entity/remove` | yes | frees an edict |
  | edit entity | `entity/edit` | yes | sets key-values on an edict as its spawn would parse them (EDICT-8) |
  | spawn player at | `player/spawn_at` | yes | moves the player to an origin and angles, as a teleporter would |
  | dock | `window/place` | yes | places the host's window at a rectangle of the desktop and keeps it above other windows or not (BRIDGE-4.10), so it stays beside the IDE (ENG-9) |
  | swap map | `map/swap` | yes | puts a new build of the running map's BSP in place of the old, keeping every edict and global, each brush entity of the map given its model in the new build (BRIDGE-4.14, BRIDGE-4.15, BRIDGE-4.17, BRIDGE-4.18, MAP-14) |
  | hold buttons, turn | `input` | yes | holds the player's buttons as their keys' `+` and `-` commands do, turns the view, and sends an impulse or Hexen II's inventory key (AGPLAY-1.1 to AGPLAY-1.4) |
  | advance | `advance` | yes | runs a number of whole host frames on the stopped clock, the game paused first if it ran, until one of its `until` conditions holds, and answers once they have run, with the state digest (AGPLAY-1.5, AGPLAY-1.6, AGPLAY-2.2, AGPLAY-3.1) |
  | read the state | `state` | yes | answers with the state digest: the level, whether the player plays, the status bar's numbers, where the player is, the entities near it (AGPLAY-2) and what the player sees (AGPLAY-5) |
  | keep a checkpoint | `checkpoint` | yes | keeps a named copy of the running game, its world, its clients and their links, until the game stops (AGPLAY-3.5) |
  | restore a checkpoint | `restore` | yes | puts a named copy back in place of the running game, paused, and answers with the state digest (AGPLAY-3.6) |
  | walk to a place | `goto` | yes | walks the player along the bots' route to a point or an edict, holding its buttons, the game paused first if it ran, and answers once the walk ends, with the state digest (AGPLAY-4) |
  | look for the exit | `find_exit` | yes | has a bot's mind play the player, which looks for the level's exit by what it sees, the game paused first if it ran, and answers once that ends, with the state digest (AGPLAY-6) |

- **BRIDGE-4.10** `window/place` takes the window's outer frame as `x`, `y`, `width` and
  `height` in the desktop's logical points, from the top left of the main display, and
  `above`, whether the window stays above other windows (`window.place.params.json`); its
  result is `null`. The host moves and sizes its window before its next frame and keeps it
  where it was put until the next `window/place`; a width or height below 1 is answered with
  `-32602` (invalid params). A host with no window (`--headless`), or one whose windowing
  system lets a client neither move nor raise its window (Wayland), leaves the capability off
  (BRIDGE-2.6).

- **BRIDGE-4.11** `reload` with `dry_run` true reads its `progs` as BRIDGE-4.8 says. It answers with
  the result a reload would give, from the same migration run over a copy of the running world, with
  the breakpoints it would clear. The running world, its progs, its breakpoints and its pause are
  unchanged, and no event is sent. The editor reads it before a reload to say what the reload would
  reset (P3-10).
- **BRIDGE-4.12** `entity/spawn` runs the spawn function as the map's load runs it (EDICT-8,
  `sv.state` `ss_loading`). So a map entity added in the editor reaches the running game with no
  recompile (MAP-12) and behaves as one loaded with the map. Its precaches work. A think it sets
  runs on the next frames, linking it by `target` to entities spawned before or after it. A precache
  of a model or sound the map has not precached is answered with `-32602` (invalid params). The
  edict is freed and the precache lists are left as they were. The client read the lists when it
  joined, so a new name waits for the map to load again. A deliberate divergence: id's
  `PF_precache_model` stops any precache once the server is active ("Precache can only be done in
  spawn functions"), which would refuse nearly every entity.
- **BRIDGE-4.13** `entity/spawn`, `entity/edit` and `entity/remove` take `map_entity`, so the
  editor's edits reach the running game (MAP-12). It is an entity's place in the map editor's list
  of the map's entities, counted from 0, the world. `entity/edit` and `entity/remove` take it in
  place of `edict`. A `map_entity` that is not a whole number from 0 is answered with `-32602`
  (invalid params). The host keeps, for each entity of the lump it loaded, its classname and the
  edict its spawn left in use with that edict's `freetime`. It keeps no edict for an entity
  inhibited (EDICT-8.4), classless (EDICT-8.5) or freed by its own spawn function. An edict a later
  entity of the lump took is that one's. `map/loaded` gives the classnames in order as `classnames`,
  for the editor to check its own list against. An entity is in its edict while the edict is in use
  with the `freetime` it had then and holds its classname. These are in none:
  - one freed since (EDICT-7.1), even with its edict reused, which keeps its `freetime` (EDICT-6.5);
  - one whose edict a helper took.

  `entity/spawn` with `map_entity` puts the new edict at that place with the spawn's classname, the
  entities from it on moving one later. When the spawn is refused or fails, no edict is put there.
  `entity/remove` with `map_entity` takes the entity out of the list, the later ones moving one
  earlier. It frees the entity's edict when it is in one, and answers `{}` when it is in none.
  `entity/edit` of an entity in no edict is answered with `-32004` (no such edict). A saved game
  loaded starts the list empty. Not id's: the engine keeps no entity's place in the lump.
- **BRIDGE-4.14** `map/swap` reads its `bsp`, a host path when absolute and otherwise a name on the
  game's search path, and takes `models`, a list of `map_entity` (BRIDGE-4.13) and `model`, the
  brush model `*n` that entity has in the new BSP. It is answered with `-32602` (invalid params),
  and nothing changes, in these cases:
  - The BSP does not load.
  - A `model` is not `*n` with `n` from 1 to the new BSP's last brush model.
  - A `model` is not in the map's model precache list. The client read that list when it joined, so
    a brush entity added since the map loaded waits for the map to load again (BRIDGE-4.12).

  It is answered the same when an edict in use shows, by its `modelindex`, a brush model `*n` that
  `models` does not place. That edict is not one of the map's entities, and its `*n` may be another
  brush in the new build. So the map is loaded again instead. While a frame is stopped at a
  statement it is answered with `-32008` (stopped in frame), as `reload` is (BRIDGE-4.7). It runs
  between two server frames. Not id's: the engine has no command that changes a running map's BSP.
- **BRIDGE-4.15** The swap keeps every edict, field and global as it is, runs no QuakeC and sends no
  message to the player. The player stays where they stand and keeps their health, items and view.
  Each entity keeps its think, its velocity and its state. In their place it makes the world's
  collision from the new BSP as `SV_ClearWorld` does at a map's load (WORLD-5.1). The world is model
  index 1. Each brush model `*n` is at its place in the model precache list, where the map's load
  put it. A brush model the list does not have takes no index, so the models precached after the
  map's keep theirs. Each other BSP the map precached (an item's `maps/b_bh25.bsp`) keeps its hulls
  at its own index. The PVS and the brush models' bounds `setmodel` reads (WORLD-8.2) are the new
  BSP's too.
- **BRIDGE-4.16** **Withdrawn** 2026-11-15: it gave a model to each entity of `models` in an edict
  as BRIDGE-4.13 finds it, which needs the edict to hold the lump's classname. LibreQuake's
  `func_door` names itself `door`. So a brush entity whose spawn function renames it, as that one's
  does, was not found and the swap refused it. Replaced by BRIDGE-4.18.
- **BRIDGE-4.17** A host that draws (a window, or `--headless` with a GPU device) answers `map/swap`
  once it has made the new BSP's mesh, before its next frame. The mesh is its faces, the lightmaps
  and `.lit` beside it, and the brush entities' models by their new `modelindex`. A build it cannot
  draw is answered with `-32603` (internal error) and the reason, and nothing changes; one it draws
  is swapped in, answered, and drawn from then on. A host that draws nothing swaps at once. The
  editor matches its map's entities to the new BSP by place, not by `*n`. A brush entity's `*n` is
  its place among the map's brush entities, so deleting one renumbers those after it. An entity the
  editor removed or added has already left or entered the game (BRIDGE-4.13). So the game follows
  the map.
- **BRIDGE-4.18** This is for each entity of `models` whose edict is still the one its spawn left in
  use, with the `freetime` it had then (BRIDGE-4.13), whatever classname it holds now. It takes its
  `model`'s bounds as its `mins`, `maxs` and `size`, as `setmodel` sets them. When it shows a model
  (`modelindex` not 0), its `model` field takes that name and its `modelindex` that name's place in
  the precache list. A spawn function may rename its entity, as LibreQuake's `func_door` names
  itself `door` (`doors.qc`), and one may set a model and then show none, as id 1.01's `InitTrigger`
  (`subs.qc`) does for a trigger: `setmodel`, then `modelindex` 0 and `model` "", so a trigger keeps
  showing nothing and touches where its brush now is. An entity in no edict is passed over. Then
  every edict in use but the world is linked again (`SV_LinkEdict` without touching, WORLD-6), in
  edict order, since the new collision starts with none linked; an edict with no solid stays
  unlinked as before. The result is `swapped`, the number of edicts given a model.
- **BRIDGE-4.19** `player/spawn_at` takes `room`: The values are:
  - `exact`, or no `room`, puts the player at `origin` as a teleporter would (BRIDGE-4.9).
  - `find` puts it where its box is in nothing solid, the world's or an entity's, as
    `SV_TestEntityPosition` finds it (WORLD-7.6). It tries `origin` first. Then it tries each height
    a whole unit at a time up to 64 above or below it, above before below at each distance. When no
    height tried is free it is answered with `-32602` (invalid params) and the player stays where it
    was.

  The result's `origin` is where the player was put. `find` is not id's. A teleporter's `setorigin`
  checks nothing, and `SV_CheckStuck` then moves a player in solid back to its `oldorigin`
  (PHYS-8.7), the last place it was free. So a player put beside a button was found at the map's
  start.
- **BRIDGE-4.20** Paused by a run error (BRIDGE-3.3), `inspect` with `stack` answers the stack of
  the run that failed, the one its `qc/error` carried. `evaluate` reads in that stack's frames, as
  at a stop. The next server frame that runs forgets it.

## BRIDGE-5 Values

**Source:** this design; PROGS-16, the eight QC types.

### Behaviour

- **BRIDGE-5.1** A QuakeC value is an object with its `type`, one of `float`, `vector`, `string`,
  `entity`, `field`, `function`, `integer`, `uint`, `int64`, `uint64`, `double` and `void`, and its
  `value` (`bridge-schema/value.json`). The
  `value` is:
  - a number for a float;
  - an array of three numbers for a vector;
  - a string for a string;
  - an edict number for an entity;
  - a field's name for a field;
  - a function's name for a function;
  - a number for `integer`, `uint`, `int64`, `uint64` and `double`, FTE's number types (FTEVM-19.1);
  - nothing for `void`.
- **BRIDGE-5.2** The other values are:
  - An edict is its number, 0 the world.
  - A time is seconds as a number.
  - A vector is `[x, y, z]`.
  - An engine stack frame names the engine function and is marked `engine`.
  - A key-value is the two strings as a map entity holds them.

## BRIDGE-6 Compatibility

**Source:** this design.

### Behaviour

- **BRIDGE-6.1** A member a receiver does not know is ignored: no schema here forbids
  additional properties, and a client or host validating a message must not reject one for
  an unknown member.
- **BRIDGE-6.2** A notification whose method a receiver does not know is ignored; a request
  whose method the host does not know is answered with `-32601` (method not found).
- **BRIDGE-6.3** A change that adds an optional member, a new event or a new capability-flagged
  command raises the `minor` version. These changes raise the `major` version, and withdraw the
  statements they change:
  - one that removes or renames a member, method or capability;
  - one that makes an optional member required;
  - one that changes a member's type or meaning.
- **BRIDGE-6.4** A new command is capability-flagged from the version that adds it; a flag is
  removed only by a `major` change.

## BRIDGE-7 Errors

**Source:** this design; JSON-RPC 2.0, section 5.1, "Error object"
(`specs/jsonrpc/2.0/specification.html`).

### Behaviour

- **BRIDGE-7.1** The error codes are JSON-RPC's and the host's own in JSON-RPC's reserved
  range for implementation-defined errors, `-32000` to `-32099`:

  | Code | Name | When |
  | --- | --- | --- |
  | `-32700` | parse error | the content is not JSON |
  | `-32600` | invalid request | the content is not a JSON-RPC 2.0 object, or is a batch |
  | `-32601` | method not found | a request's method is unknown (BRIDGE-6.2) |
  | `-32602` | invalid params | the parameters fail their schema (BRIDGE-4.2) |
  | `-32603` | internal error | the host failed in a way the others do not name |
  | `-32001` | incompatible version | `initialize` with another major (BRIDGE-2.7) |
  | `-32002` | not paused | a command that needs a paused host (BRIDGE-4.3) |
  | `-32003` | not initialized | a request before `initialize` (BRIDGE-2.1) |
  | `-32004` | no such edict | an edict number not in use (BRIDGE-4.5) |
  | `-32005` | unsupported | a command whose capability is off (BRIDGE-2.6) |
  | `-32006` | bad value | a value of the wrong type for a field (BRIDGE-4.4) |
  | `-32007` | no such breakpoint | a breakpoint id or line the host cannot resolve (BRIDGE-4.5) |
  | `-32008` | stopped in frame | a command that changes the world while a frame is stopped (BRIDGE-4.6) |

- **BRIDGE-7.2** An error's `message` is for the person; its `data`, when present, is an
  object the schema of the command may describe; a client acts on the `code`, never on the
  message's text.
