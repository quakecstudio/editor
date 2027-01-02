# qs-sim

The game's server: the part of Quake that knows where everything is and what happens next. It loads a map,
creates the map's entities, and runs the game frame by frame. The game's own rules, such as what a shotgun does,
are QuakeC. This crate runs that QuakeC and does the engine's half: moving things, stopping them at walls,
and telling each player what they can see.

It plays Quake, QuakeWorld and Hexen II, and does what id's own server does, down to the bytes that it sends.
So much of the code follows id's C, and a function that does so names id's in its first line. Drawing, sound and
keys are not here: [`qs-game`](../qs-game/README.md) does those.

- **Layer:** L4 bridges.

## Two words to know

- A **`World`** is one level being played. It is what other crates use.
- A **`ServerCall`** is the server while it runs. It holds the QuakeC program's memory and the server's own
  (`Server`), so nearly all of the engine's code here is methods on it.

## Where things are

| Place | What is there |
| --- | --- |
| `world.rs` | `World`, and `World::frame`, which runs one frame |
| `world/load.rs`, `world/spawner.rs`, `spawn.rs` | Loading a map and creating its entities |
| `world/signon.rs`, `clients.rs` | A player entering the game, and what the server keeps for each one |
| `world/level_change.rs`, `world/save.rs`, `world/hub.rs` | What goes to the next level, saved games, and Hexen II's levels that you can come back to |
| `server.rs`, `server/call.rs` | `Server` and `ServerCall` |
| `builtins.rs` | What the engine does when QuakeC calls it, such as `traceline` or `setorigin` |
| `physics.rs`, `physics/pusher.rs` | How each kind of entity moves: grenades and falling items, and doors and lifts |
| `physics/rules.rs` | The rules in which Quake, QuakeWorld, Hexen II and FTE move things differently |
| `physics/portals.rs` | What moves through a portal of FTE's |
| `player.rs`, `pmove.rs` | How a player moves, and how a QuakeWorld player moves |
| `monster_move.rs` | How a monster walks |
| `collision.rs`, `collision/` | What a moving box hits. `fte_move.rs` and `fte_trace.rs` are FTEQW's world, for a program that FTE runs |
| `fte_map.rs` | FTEQW's builtins that look at the map or trace a move through it |
| `fte_models.rs`, `collision/model_hits.rs` | The models that FTE reads, as a program asks about them, and traces that strike their surfaces |
| `messages.rs`, `messages/`, `protocol.rs` | What each player is sent, and the numbers those messages use |
| `console.rs`, `user_commands.rs`, `settings.rs` | The console, the commands that a player sends (`god`, `say`), and settings such as `sv_gravity` |
| `world/fte_builtins.rs` | The numbers of a program's builtins under FTEQW, found as the program loads |
| `game_folder.rs` | `GameFolder`: the files on the disk that a program may read and write |
| `fte_start.rs`, `console/fteqw.rs` | How FTE's engine starts a game: the commands, settings, program and first map, and the console commands for them |
| `input.rs`, `keys.rs` | Turning keys and the mouse into a player's move |
| `world/bots.rs`, `world/bodies.rs` | Adding and removing bots, and what a bot can read of the level |
| `world/edit.rs`, `world/reload.rs`, `world/swap.rs`, `world/fire.rs`, `debug.rs` | What the IDE does to a running game: change an entity, load new code or a new map, set off a trigger, stop at a breakpoint |
| `scenario.rs` | Playing a written list of moves and checking the result |

A file or folder named `quakeworld`, `hexen2` or `fteqw` holds what that game or engine does differently from
Quake.

## One frame

A player walks up to a door in single player Quake:

1. The host gives the player's move to `World::set_command`, then calls `World::frame`.
2. The console's waiting commands run. A command such as `map` ends the frame here, because the host has to
   carry it out.
3. `World::run_client` reads the move. `client_think` in `player.rs` turns it into a speed.
4. `physics` in `physics.rs` goes through every entity in order. The player comes first: the QuakeC's
   `PlayerPreThink` runs, and `walk_move` moves the player until the door stops it.
5. The player now touches the trigger in front of the door. So `link_and_touch` runs the trigger's QuakeC, which
   starts the door. Then the QuakeC's `PlayerPostThink` runs.
6. Later in the same pass, `physics_pusher` moves the door a little way. An entity whose time to think has come
   runs its QuakeC as well.
7. `send_client_messages` in `messages.rs` writes what the player might see and what the QuakeC said to them.
8. The host takes that with `World::take_messages`, and draws it.

QuakeWorld's frame is different, and is in `world/quakeworld.rs`.

## Where to add things

| To add | Go to |
| --- | --- |
| A function that QuakeC can call | `Server::call` in `builtins.rs` |
| A console command | The table in `console.rs`, or `user_commands.rs` when a player sends it to the server |
| A setting | `settings.rs` |
| Something that the IDE does to a running game | A file of its own in `world/` |
| A way for an entity to move | `MoveType` and `move_entity` in `physics.rs` |
| A way in which one game moves things differently | A rule in `physics/rules.rs` |

**Spec:** [the world](../../docs/spec/engine/world.md), [physics](../../docs/spec/engine/physics.md),
[the games' physics rules](../../docs/spec/engine/physics-rules.md),
[monsters' moves](../../docs/spec/engine/move.md), [messages](../../docs/spec/engine/net.md),
[QuakeWorld](../../docs/spec/quakeworld.md) and [Hexen II](../../docs/spec/hexen2.md).
