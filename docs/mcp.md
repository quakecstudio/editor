# MCP: QuakeC Studio's tools for other agents

`quakec-ide mcp` serves the agent's tools over the Model Context Protocol (P4-13, AGT-7, PRIN-6).
The tools are the IDE's own commands. They are the ones the palette, the command line and the
built-in agent run. So an outside agent can do what the built-in one does, and no more.

```text
quakec-ide mcp [<project>] [--dialect <vanilla|fteqcc>] [--read <dir>]... [--write <dir>]...
               [--read-only] [--game <folder> | --connect [<socket>]]
```

The server opens the project, which is the current directory when none is named. It then reads one
JSON-RPC message per line from stdin and answers each on stdout. It writes nothing else to stdout.
The server answers two kinds of line with JSON-RPC's parse error, code -32700 and `id` null:

- a line that is not JSON;
- a line longer than 16 MiB, the most rmcp's transport reads. The server reads past the line
  without keeping it.

After either, the next line is read as usual.

When stdin ends, or stdout fails because the client has gone, the server stops. Before it stops,
it keeps the open map's unsaved edits, if it has any. It writes them to a backup in `autosave/`
beside the map, as `map.backup` does, and says where on stderr. `map.restore_backup` puts them
back.

The server runs headless, so an agent that plays a map to look at it opens nothing on the person's
screen:

- No window opens.
- A game it plays runs in the preview host with no window and no sound (`--headless`).
- The game's frames are drawn offscreen for `engine.screenshot`.

On a machine with no GPU device the game still runs, and `engine.screenshot` is refused with "the
preview host does not offer screenshot".

The player is moved from the console. `engine.console` with `+forward` or `+attack` holds a button,
and with `impulse 9` sends an impulse, as a key would in the window. To watch the game an agent
plays, connect the server to the running app.

## Connecting to the running app

With `--connect`, the tools run in the open QuakeC Studio window's session instead of one of the
server's own (AGT-7):

- An edit the agent stages shows in the window's diff.
- A build is the window's build.
- The game it plays is the window's game.

The app answers on a local socket of the user's own, `app.sock` in its cache directory. On Windows
this is a named pipe named after that directory. `--connect <socket>` names another socket.

- The app must be open first, or the server stops with `no QuakeC Studio answers on <socket>`.
- The project the window has open is a root, as the server's own project is: it is read, and
  written unless `--read-only`. So the server may start in any folder.
- The window's own commands (`view.*`, `editor.*` and `help.*`) change only the window and its
  layout, so they run with no write root. `settings.set` and `settings.reset` write the user's
  settings file, so they need a write root, as any tool that writes does.
- `--connect` and `--game` do not go together, since the app plays its own game.

```bash
claude mcp add quakec -- quakec-ide mcp /path/to/your/mod --connect
```

The socket carries one JSON object per line each way (`qs_commands::remote`). A request is
`"commands"` or `{"execute": {"command": <id>, "params": <object>}}`. The answer is
`{"commands": [...]}`, `{"output": <value>}` or `{"error": <message>}`. The window runs each
request on its next frame.

## Setup

### Claude Code

```bash
claude mcp add quakec -- quakec-ide mcp /path/to/your/mod
```

Some options to add:

- `--scope project` shares the server with everyone who opens the repository. Claude Code then
  writes it to the repository's `.mcp.json`.
- `--dialect fteqcc`, after the path, is for an FTEQCC project with no `quakec.toml`.
- `--game <folder>` is for when the game is not where `quakec-ide` finds it.

Without `--game` the server plays the first of these there is, as `quakec-ide test`, `run` and
`doctor` do:

1. the folder `QS_GAME_DIR` names;
2. the one chosen in QuakeC Studio (the user's settings' `game.folder`);
3. the first install found in the stores' usual places.

### Other clients

Any MCP client that launches a stdio server takes the same command and arguments. In a
client configured by JSON:

```json
{
  "mcpServers": {
    "quakec": {
      "command": "quakec-ide",
      "args": ["mcp", "/path/to/your/mod"]
    }
  }
}
```

## Protocol

The server speaks the protocol through [`rmcp`](https://crates.io/crates/rmcp), the Rust SDK of the
protocol's own project (`modelcontextprotocol/rust-sdk`). So it follows the specification as that
SDK tracks it. It answers both eras of MCP:

- **Modern clients** (MCP 2026-07-28) name the version and their capabilities in each request's
  `_meta`. `server/discover` lists the versions served, `2026-07-28` among them, and each
  result carries `"resultType": "complete"`.
- **Legacy clients** open with `initialize` (MCP 2025-11-25, 2025-06-18, 2025-03-26 or
  2024-11-05) and get the version they asked for back. A client that asks for another version gets
  one that rmcp serves.

Either way the server keeps no state of the conversation. The project and the roots are set
when it starts.

## Tools

The server's own session offers the commands `quakec-ide run` offers (PRIN-3). These are all the
app's commands but three kinds, which act on a window the server does not have:

- the window's own;
- the settings' (`settings.*`);
- the layout's (`view.*`, `panel.*` and the like).

With `--connect` the tools are the running app's, the window's own among them. The server lists the
session's registry, so a new command is a tool with no list to add it to.
[`commands.md`](commands.md) is the whole list, generated from the registry. `commands.list` answers
the session's.

Each tool tells the client whether it only reads (MCP 2026-07-28, `ToolAnnotations.readOnlyHint`:
"If true, the tool does not modify its environment."). It says what its command declares
(`Command::ACCESS`), and a command that does not say may write. So a client can run the reading
tools without asking.

Nothing is said of `openWorldHint`, so the client takes its default ("Default: true"). The terminal
and the tasks run whatever they are given.

The tools an agent's loop most often uses:

| Tool | What it does |
| --- | --- |
| `project.symbols`, `project.check` | The project's definitions; its errors and warnings |
| `symbol.definition`, `symbol.references`, `symbol.hover` | Where a name is defined and used, and what it is |
| `engine.builtins` | An engine's builtins for a module kind |
| `project.compile` | Builds the project: whether it is clean, its counts and each module's problems |
| `project.test` | Runs the project's `test_` functions and `tests/*.scenario` files ([`spec/qc-tests.md`](spec/qc-tests.md)) |
| `vm.run` | Calls one QuakeC function in the VM over a mock engine |
| `scenario.run` | Plays a scenario file in the server simulation ([`spec/scenario.md`](spec/scenario.md)) |
| `edit.stage_change`, `edit.accept`, `edit.reject`, `edit.staged` | Stages a change as hunks, decided one by one; nothing is written to disk until accepted and saved |
| `file.read`, `file.save` | A file's current text, unsaved edits included; writes a file's text to disk |
| `checkpoint.create`, `checkpoint.list`, `checkpoint.restore` | Checkpoints of the project, restored deletions and all |
| `preview.play`, `preview.reload`, `preview.stop`, `preview.poll` | The live game: start it, reload the program, stop it, read its events |
| `engine.inspect`, `engine.console`, `engine.screenshot` | The running game's edicts, globals and stack; a console command and its output; a frame as a PNG |
| `game.add_bot`, `game.remove_bot` | Brings a bot into the running game, at a skill and with a name, or drops one from it ([`spec/bots.md`](spec/bots.md)). A bot needs a coop or deathmatch game, which `preview.play`'s `game` or `preview.set_game` starts. A refusal says so |
| `game.act` | Plays the running game as its player ([`spec/agent-play.md`](spec/agent-play.md)). It holds the buttons given and lets go the rest, turns the view, and sends an impulse or Hexen II's inventory key. It then runs that many frames of 1/72 s on the stopped clock and answers with the state digest after them.<br>With `until` the frames stop on the first frame one of its conditions holds: death, damage, a foe heard, a level change or end, near a point or an edict, an edict removed, or a field holding a value.<br>The game stays paused between calls until `preview.resume` |
| `game.checkpoint` | Keeps a copy of the running game under a `name` ([`spec/agent-play.md`](spec/agent-play.md), AGPLAY-3). The copy has the world, the player's client and input, the bots and the buttons `game.act` holds. It is kept until the game stops or its progs are reloaded, up to 32 at once |
| `game.restore` | Puts back the copy `game.checkpoint` kept under the `name`, and leaves the game paused. It loads the copy's level first when another is running. The same `game.act` calls from it run as they did from the checkpoint. Answers the state digest |
| `game.goto` | Walks the player to a `point` or an `edict` along the bots' route, holding the player's own buttons, for at most `frames` ([`spec/agent-play.md`](spec/agent-play.md), AGPLAY-4). The walk stops on `level_change`, `damage`, `foe`, `sound`, `arrived`, `stuck` or `done`, or runs no frame on `no_route`. Answers as `game.act` does |
| `game.find_exit` | Has a bot play the player, which looks for the level's exit by what it sees, for at most `frames`, in Quake and Hexen II ([`spec/agent-play.md`](spec/agent-play.md), AGPLAY-6). It stops on `death`, `level_end`, `level_change`, `no_route` or `done`. It keeps what it has learnt for the next call. Answers as `game.act` does |
| `game.state` | Reads the running game's state digest ([`spec/agent-play.md`](spec/agent-play.md), AGPLAY-2). It has:<br>- the level;<br>- whether the player is alive, dead, at an intermission or the finale, or its level is loading;<br>- what the player's status bar shows;<br>- where the player is and looks;<br>- the sounds the player heard;<br>- the entities near the player within `radius` (1024 when absent) |
| `map.open`, `map.new`, `map.list_entities`, `map.staged_hunks` | `map.open` opens a `.map` file. `map.new` makes a new one in the project, holding a world with the keys given, and opens it. `map.list_entities` lists its rooms and entities. `map.staged_hunks` lists the map edits waiting for review |
| `map.build_room`, `map.build_passage` | `map.build_room` builds one room of a shape of id's levels into the open map: a pillared hall, an eight-sided domed chamber, a hall around a pit, a room on two levels, a courtyard, a cross, a vault, an atrium, a junction, a lake, a turn, a stair tower, an arcade, a diamond or a gallery. The room has its lights and is sealed but for the doorways asked for. The answer has its doorways and where things may stand.<br>`map.build_passage` builds a passage between two doorways, with stairs where their floors differ and a door when asked (L-49) |
| `map.generate` | Makes a random playable level in the project and opens it (L-48). It has rooms of seven shapes joined by passages, stairs and doors, from a start to an exit, with lights, monsters, weapons and a key. Its textures are from the game's own levels. One seed and size give one level. The answer names each room's shape and a place to stand in it |
| `map.brushes`, `map.summary` | `map.brushes` lists an entity's brushes, each with its place, the box around it and its textures. `map.summary` gives the map in short: its bounds, brush and entity counts, entities by classname and textures by face |
| `map.place_entity`, `map.set_key` | Places an entity; sets one of an entity's keys |
| `map.brush_create`, `map.brush_shape`, `map.brush_delete`, `map.brush_move`, `map.brush_texture` | Adds a box brush, or a shape of brushes (cylinder, cone, arch, spheroid, rock, curve, stairs); deletes, moves or retextures brushes |
| `map.brush_clip`, `map.brush_vertex`, `map.brush_vertices`, `map.brush_split_edge`, `map.brush_split_face`, `map.brush_chamfer`, `map.brush_extrude`, `map.brush_scale`, `map.brush_shear`, `map.brush_sweep` | Reshapes a brush: clips it by a plane, moves its corners, splits, chamfers, extrudes, scales, shears or sweeps it |
| `map.brush_subtract`, `map.brush_merge`, `map.brush_intersect`, `map.brush_hollow` | CSG: carves a brush out of the others of its entity, merges brushes into their convex hull, keeps their common solid, hollows a brush into walls |
| `map.compile`, `map.find_leaks` | Compiles the map as it is in the editor to a BSP beside it, with its portal and leak files; reports whether it leaks without writing a file |
| `map.save`, `map.play_from_here` | Saves the open map; compiles and lights it and plays it with the player at a point, or at the map's own start |

A map tool that edits makes its edit at once, as an outside agent's edit of a file is made (L-43).
The server begins no review for it, so nothing waits for a person when the agent is done. Either of
these takes the edit back:

- `edit.undo`;
- a restored checkpoint, which reads the open map again from its file.

While a map is open, `edit.undo` and `edit.redo` are held to the write roots as the map tools are,
since what they change may be the map.

The built-in agent's map edits are the ones staged as hunks (P6-21). `map.stage`,
`map.accept_hunks` and `map.reject_hunks` are still tools. An agent that wants its own edits held
for a look can begin a review and decide it.

`map.open`, `map.new` and `map.generate` write, since they replace the open map, its unsaved and
staged edits with it. A map tool that edits, compiles, saves or plays also needs the open map's file
under a write root, since `map.compile` and `map.save` write beside it. The server asks
`map.list_entities` for that file first.

`map.save` writes the map as it is in the editor. `preview.play` of a map the project compiled reads
its BSP from beside the open map of that name, or from the project's `maps`. With `--connect`, an
edit made while the person has the map's review open in the app joins that review, as an edit of
theirs does.

### Writing QuakeC

The server's instructions send an agent to `project.reference` before it writes or debugs QuakeC
(L-45, L-46). It answers one topic of the agent reference (`docs/agent-reference/`):

- `quakec`: the language in short and how a mod runs.
- `vanilla`, `rerelease` and `fteqcc`: each dialect the compiler takes, in full, with the mistakes a
  model makes in it.
- `entities`: what the engine calls, how an entity moves and collides, the builtins by what they are
  for, what the language does that C does not, and debugging.
- `monsters`, `weapons`, `items` and `triggers`: how each is written, from id's own, and every place
  a new one is added.
- `models`: what a model is and how to recolour, scale and reframe one.
- `workflow`: tests and scenarios.
- `maps`: building a map.

The built-in agent reads the same text.

### Changing how something looks

A monster's, a weapon's or an item's shape, skin and poses are its `.mdl` model (L-47). The
`model.*` tools read one and change it. Each change is one step with undo:

- `model.inspect` reads a model.
- `model.copy_from_game` makes a project's own file of a model of the game.
- `model.import` makes one of a mesh in an `.obj`, `.iqe`, `.fbx`, `.md5mesh` or `.smd` file.
- `model.recolor`, `model.export_skin` and `model.set_skin` are for its skins.
- `model.scale` and `model.move` change its size and place.
- `model.rename_frames`, `model.remove_frames` and `model.add_frames` are for its frames.

The reference's `models` topic says what a model is and how to give a monster a look of its own.
Play puts a project's own `progs`, `sound` and other asset files where the game reads them.

### Building and reviewing a map

The server's instructions give an agent this order (L-40), which is the one a person follows:

1. `map.new` makes the map, or `map.open` opens one. `map.list_textures` lists the textures there
   are. Those of the game's own levels are among them, so a map needs no WAD of its own.
2. Build the rooms in either of two ways:
   - `map.build_room` builds a whole room of one of seven shapes, and `map.build_passage` joins it to
     the next (L-49). The reference's `maps` topic says what each shape is and needs.
   - `map.brush_create` makes a box and `map.brush_hollow` hollows it into walls. To join two such
     rooms, give `map.brush_subtract` a box across the walls between them. It carves the box out of
     every brush the box overlaps and removes the box.
3. The `map.brush_*` tools take a brush by its place among its entity's brushes. Each answers two
   things:
   - `brushes`: the places of the brushes it made or changed, such as the box just added, the walls
     of a hollowed room or the pieces a cut left.
   - `total`: how many brushes the entity now has.

   A tool that changes how many brushes the entity has (a hollow, a clip, a cut, a merge, a delete)
   moves the places of the brushes after the one it worked on. An answer from before it is stale for
   those. `map.brushes` lists the places, each with the box around the brush and its textures. It
   lists all of them or those touching a box, for a map someone else built.
4. `map.place_entity` puts in the player start, the lights, the monsters and the items, with keys
   such as `light` and `angle`. `map.make_brush_entity` makes a door or a platform of a brush.
5. `map.issues` and `map.find_leaks` say what is wrong: a missing player start, an entity the
   QuakeC does not know, a leak with its trail. `map.save` writes the file.
6. Review the map:
   - `map.summary` counts what the map holds and `map.list_entities` lists its entities.
   - With a `path` under a read root, `map.summary` reads a `.map` file from the disk without opening
     it. This is how a set of maps is compared. `most_textures` cuts its list of textures to the most
     used, and the count of them all is still given.
   - `map.play_from_here` compiles and lights the map and starts the game at a point.
     `engine.screenshot` writes the frame as a PNG the agent can look at.
   - With `start` paused the game waits where the player was put. Its monsters stand where the map
     put them and are not yet awake, which is the picture to review a room by. `preview.resume` plays
     on.
   - The answer of `map.play_from_here` names the light where the player stands and the entities that
     stand in the dark (`dark`), so an unlit room is found without a picture.

Each of these edits is made at once, as above.

`tools/list` gives each tool's input schema, the command's parameter schema. A tool whose
command the server's registry lacks is not listed. A command that fails answers
`"isError": true` with its message, which the model can act on. An unknown tool is a protocol
error.

## Roots

A tool may only touch files under the roots the server was started with:

- **Reading:** the project, and each `--read` directory.
- **Writing:** the project, unless `--read-only`, and each `--write` directory.

The project is the one the session has open. Over `--connect` it is the app's.

Every path a tool's arguments name must lie under a root the tool may use, after `.` and `..` are
worked out. A path is a `path` field, or one ending in `_path`. The root it needs is:

- a read root, for a tool that only reads;
- a write root, for a tool that writes;
- a read root, for a parameter that the command declares it only reads (`Command::READS`), though
  the tool writes elsewhere. The schema marks each such parameter with `"x-path-use": "read"`.
  `texture.import` reads its PNG where it is and writes the project's WAD, so `--read ~/assets`
  is enough for the PNG. `preview.choose_game` reads the game in place and keeps the choice in
  the user's own settings, so `--read ~/Games` is enough for it.

A tool that writes (a build, an edit, a checkpoint, the game) also needs the project under a write
root. A call outside the roots is refused as a tool error before the command runs.

## Tests

`crates/qs-mcp/src/tests.rs` drives the server with JSON lines, as a client writes them:

- the legacy handshake and calls;
- modern requests and `server/discover`;
- protocol and tool errors;
- the roots, and a read-only project;
- a session that does not start;
- a server connected to an app's session, its staged edit there;
- the map tools listed with their schemas, and the review's decisions not;
- a sealed room built and compiled through the map tools alone, nothing left waiting for review and
  its last edit undone;
- a read-only server refusing every map tool that writes;
- a server connected to an app, refused an edit of a map outside the write roots.

Three other tests cover the rest:

- `crates/qs-commands/src/tests/remote.rs` tests the socket's host and client.
- `apps/desktop/src/tests/window.rs` tests a command sent to the window over the socket.
- `apps/cli/src/tests.rs` runs `quakec-ide mcp` on a project end to end, and `--connect` with no app.

### A recorded session

Claude Code was given only this server's tools, on id's QuakeC 1.01 over LibreQuake's `start` map
(`quakec-ide mcp <mod> --game librequake-lite`). It was asked to make the player spawn with 150
health, compile, and prove it with a scenario. It took 11 turns:

1. It read `client.qc`.
2. It staged the change and `tests/health.scenario` with `edit.stage_change`, then accepted and
   saved them.
3. It compiled (`"clean": true`).
4. It ran the scenario (`expect field player health == 150` passed).
