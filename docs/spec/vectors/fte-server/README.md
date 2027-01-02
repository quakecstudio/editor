# FTE server vectors

Each `.qc` file here is a program for a server. It defines `test`, which prints what builtins do. The
`.txt` file beside it is what FTEQW's own dedicated server printed while it ran `test`. Nobody writes
those lines by hand.

| File | What it is |
| --- | --- |
| [`room.map`](room.map) | The map every program runs on |
| [`text.qc`](text.qc) | Texts: their characters, encodings, colours, comparisons and info strings |
| [`numbers.qc`](numbers.qc) | Numbers, vectors and angles, and entities that turn |
| [`words.qc`](words.qc) | Texts cut into words, and `sprintf` |
| [`stores.qc`](stores.qc) | String buffers and hash tables |
| [`settings.qc`](settings.qc) | Settings that a program reads, sets and makes |
| [`memory.qc`](memory.qc) | Memory that a program takes, and pointers |
| [`files.qc`](files.qc) | Files that a program reads and writes, and searches for files |
| [`engine.qc`](engine.qc) | The time, functions that a name runs, requests, and errors |
| [`entities.qc`](entities.qc) | Entities: found, made, copied, removed, and written as text |
| [`addons.qc`](addons.qc) | A program that adds another, [`added/addon.qc`](added/addon.qc), and what they share |
| [`programs.qc`](programs.qc) | The program's own functions and globals by name, and words that are watched |
| [`moves.qc`](moves.qc) | Points and boxes moved past the map and its entities, portals, and triggers that are touched |
| [`physics.qc`](physics.qc) | Entities that fall, bounce, fly, follow, push and turn, one frame of 0.05 seconds at a time |
| [`bots.qc`](bots.qc) | A bot that the frames move as Quake moves a player, by steps, water, ladders and edges |
| [`player.qc`](player.qc) | A player that the program moves by its own commands, and every setting of that move |
| [`walking.qc`](walking.qc) | Monsters that step, and entities put on the ground |
| [`spawning.qc`](spawning.qc) | How a level's entities are read, chosen and spawned |
| [`commands.qc`](commands.qc) | The commands that a program gives the console, and those that the console asks it about |
| [`digests.qc`](digests.qc) | Digests of texts and of memory, and bytes written as text |
| [`checking.qc`](checking.qc) | A program that chooses itself what is done with each entity |
| [`surfaces.qc`](surfaces.qc) | The faces of brush models, what can be seen from a place, and names of the console |
| [`models.qc`](models.qc) | What a program asks about a model: its animations, events, surfaces and skins |
| [`skeletons.qc`](skeletons.qc) | Skeletons that a program makes, builds and moves |
| [`hits.qc`](hits.qc) | Traces that strike the surfaces and the boxes of a model |
| [`lists.qc`](lists.qc) | The lists of models and sounds, the boxes of models, and light styles |
| [`slots.qc`](slots.qc) | The clients' slots, their info strings and the server's own work |
| [`sounds.qc`](sounds.qc) | What the console says of sounds and of the messages that a program writes |
| [`extensions.qc`](extensions.qc) | Every extension that FTE has, and builtins that get numbers |
| [`server.qc`](server.qc) | The builtins that FTE has by id's numbers: numbers, vectors, contents, traces, entities and settings |

`cargo test -p qs-differential` runs every program in our server and compares it with the recording.
`cargo xtask oracles fte-server` builds FTE's server from its pinned source, runs the programs there
and checks the recordings. With `--record` it writes them.

## Writing a program

- The folder `added/` has the programs that a program here adds with `addprogs`. The game has
  `added/addon.qc` as `addon.dat`.
- An `.ent` file beside a program has the entities that the map has for it, in place of its own.
- The system definitions come before it, and the entry points after it. `fte_server.rs` of
  `crates/qs-differential` has both.
- To go on after `test` returns, it gives `test_frame` a function and sets `test_frames` to 1. The
  function runs at the start of every later frame, until `test_frames` is 0.
- A frame is as long as FTE's server takes. What should move by the same amount each time is put in
  `newmis`, which moves it for 0.05 seconds (FTEBI-21.65).
- It names a builtin that FTEQCC works out itself `call_` and the name, such as `call_min`. Otherwise a
  call with constants never reaches the server (FTEF-32.32).
- It prints with `dprint`, or with `print` when it sets `developer` to 0. Both servers start with
  `developer` 1, and a program sets that again at its end, because the entry points use `dprint`.
- It may read the few files that `fte_server.rs` puts in the game's folder, and write its own.
- It avoids what differs from one computer to another, such as the time and the last bits of `sin`.
